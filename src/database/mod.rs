use std::path::Path;

use crate::{
    btree::{BTree, nodeheader::NodeHeader},
    error::*,
    pager::{
        PAGE_SIZE, Page, PageNo, Pager,
        filepager::FilePager,
        metapage::{MAGIC, MetaPage},
    },
};

pub struct Database<P: Pager> {
    pager: P,
    root: PageNo,
}

impl<P: Pager> Database<P> {
    pub fn create(mut pager: P) -> Result<Self> {
        if MetaPage::is_initialized(&pager.read_meta()?.as_slice()) {
            return Err(Error::AlreadyInitialized);
        }
        //root page first then meta last so that a crash between leaves a file which  reads as no database
        let root = { BTree::create(&mut pager)?.root() };
        let mut m = Page::zeroed();
        MetaPage {
            magic: MAGIC,
            page_size: PAGE_SIZE as u32,
            root,
            freelist_head: 0,
        }
        .write_to(m.as_slice_mut());
        pager.write_meta(&m)?;
        Ok(Self { pager, root })
    }
    pub fn open(mut pager: P) -> Result<Self> {
        let meta = MetaPage::read_from(pager.read_meta()?.as_slice())?;
        //sanity check
        let root_page = pager.read_page(meta.root)?;
        NodeHeader::read_from(root_page.as_slice())?;
        Ok(Self {
            pager,
            root: meta.root,
        })
    }
    pub fn tree(&mut self) -> BTree<'_, P> {
        BTree::open(&mut self.pager, self.root)
    }
    pub fn insert(&mut self, key: i64, payload: &[u8]) -> Result<()> {
        self.tree().insert(key, payload)
    }
    pub fn get(&mut self, key: i64) -> Result<Option<Vec<u8>>> {
        self.tree().get(key)
    }
}
impl Database<FilePager> {
    pub fn create_file(path: impl AsRef<Path>) -> Result<Self> {
        Self::create(FilePager::open(path)?)
    }
    pub fn open_file(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(FilePager::open(path)?)
    }
}
