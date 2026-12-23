use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::{fs::File, path::Path};

use crate::error::*;
use crate::pager::{PAGE_SIZE, Page, PageNo, Pager};

const FREELIST_HEAD_OFFSET: usize = 16;
pub struct FilePager {
    file: RefCell<File>,
    page_count: PageNo,
    free_head: PageNo,
}

impl FilePager {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        //open database file allow read,write,create if doesn't exist and open specified path
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(path)
            .unwrap();
        //file size in bytes
        let len = file.metadata().unwrap().len();
        //verify the file size is complete eg 8192/4096=2 therefore complete
        if len % PAGE_SIZE as u64 != 0 {
            return Err(Error::Corrupt(
                "file size is not a multiple of page size".to_string(),
            ));
        }
        //init pager
        let mut p = Self {
            file: RefCell::new(file),
            page_count: (len / PAGE_SIZE as u64) as u32,
            free_head: 0,
        };
        //NEW DATABASE, reserving page 0
        if p.page_count == 0 {
            p.file.borrow_mut().set_len(PAGE_SIZE as u64).unwrap();
            p.page_count = 1;
        }
        let meta = p.read_at(0)?;
        p.free_head = u32::from_le_bytes(
            meta.as_slice()[FREELIST_HEAD_OFFSET..FREELIST_HEAD_OFFSET + 4]
                .try_into()
                .unwrap(),
        );

        Ok(p)
    }
    fn read_at(&self, no: PageNo) -> Result<&'static Page> {
        //new buffer page
        let mut page = Page::zeroed();
        let mut file = self.file.borrow_mut();
        //move the file cursor
        file.seek(SeekFrom::Start(no as u64 * PAGE_SIZE as u64))
            .unwrap();
        //read exact data to fill the buffer 4096
        file.read_exact(&mut page.as_slice_mut()).unwrap();
        Ok(Box::leak(Box::new(page)))
    }
    fn write_at(&mut self, no: PageNo, page: &Page) -> Result<()> {
        let mut file = self.file.borrow_mut();
        //move file cursor
        file.seek(SeekFrom::Start(no as u64 * PAGE_SIZE as u64))
            .unwrap();
        //write from buffer
        file.write_all(&page.as_slice()).unwrap();
        Ok(())
    }
    fn persist_free_head(&mut self) -> Result<()> {
        let mut meta = self.read_at(0).unwrap().to_owned();
        meta.as_slice_mut()[FREELIST_HEAD_OFFSET..FREELIST_HEAD_OFFSET + 4]
            .copy_from_slice(&self.free_head.to_le_bytes());
        self.write_at(0, &meta)
    }
    fn is_free(&mut self, target: PageNo) -> Result<bool> {
        let mut current = self.free_head;
        while current != 0 {
            if current == target {
                return Ok(true);
            }
            let page = self.read_at(current).unwrap();
            current = u32::from_le_bytes(page.as_slice()[0..4].try_into().unwrap());
        }
        Ok(false)
    }
}
impl Pager for FilePager {
    fn allocate_page(&mut self) -> Result<PageNo> {
        if self.free_head != 0 {
            //first free page
            let no = self.free_head;
            //get the page
            let page = self.read_at(no).unwrap();
            //extract the next free page pointer
            let next = u32::from_le_bytes(page.as_slice()[0..4].try_into().unwrap());
            //validate next pointer
            if next != 0 && next >= self.page_count {
                return Err(Error::Corrupt("invalid freelist pointer".to_string()));
            }
            //update the free_head pointer
            self.free_head = next;
            //persist the metadata
            self.persist_free_head().unwrap();
            //zero allocated page
            self.write_at(no, &Page::zeroed());
            //return the page
            return Ok(no);
        }
        let no = self.page_count;
        let new_count = self.page_count.checked_add(1).unwrap();
        self.file
            .borrow_mut()
            .set_len(new_count as u64 * PAGE_SIZE as u64)
            .unwrap();
        self.page_count = new_count;
        Ok(no)
    }
    fn read_page(&self, page_no: PageNo) -> Result<&Page> {
        if page_no == 0 || page_no >= self.page_count {
            return Err(Error::PageOutOfRange(page_no));
        }
        self.read_at(page_no)
    }
    fn write_page(&mut self, page_no: PageNo, page: &Page) -> Result<()> {
        if page_no == 0 || page_no >= self.page_count {
            return Err(Error::PageOutOfRange(page_no));
        }
        self.write_at(page_no, page)
    }
    fn read_meta(&self) -> Result<Page> {
        self.read_at(0).cloned()
    }
    fn write_meta(&mut self, page: &Page) -> Result<()> {
        let mut p = page.clone();
        p.as_slice_mut()[FREELIST_HEAD_OFFSET..FREELIST_HEAD_OFFSET + 4]
            .copy_from_slice(&self.free_head.to_le_bytes());

        self.write_at(0, &p)
    }
    fn free_page(&mut self, page_no: PageNo) -> Result<()> {
        if page_no == 0 || page_no >= self.page_count {
            return Err(Error::PageOutOfRange(page_no));
        }
        //check for double-free
        if self.is_free(page_no)? {
            return Err(Error::Corrupt("page already freed".to_string()));
        }
        //zero the page
        let mut page = Page::zeroed();
        //insert next free page pointer to free page
        page.as_slice_mut()[0..4].copy_from_slice(&self.free_head.to_le_bytes());
        //write freed page
        self.write_at(page_no, &page).unwrap();
        //update first free page to be this page
        self.free_head = page_no;
        self.persist_free_head()
    }
    fn page_count(&self) -> u32 {
        self.page_count
    }
}
