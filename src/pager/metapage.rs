use crate::error::*;
use crate::pager::{PAGE_SIZE, PageNo, Pager};
#[derive(Default)]
pub struct MetaPage {
    pub magic: [u8; 8],
    pub page_size: u32,
    pub root: PageNo,
    pub freelist_head: PageNo,
}
pub const MAGIC: [u8; 8] = *b"RUSTDB\0\x01";
impl MetaPage {
    ///create magic array filled with 0 [0;8]
    pub fn magiczeroed() -> [u8; 8] {
        [0; 8]
    }
    pub fn is_initialized(buf: &[u8]) -> bool {
        buf.len() >= 8 && buf[0..8] == MAGIC
    }
    //serialize to bytes
    pub fn write_to(&self, buf: &mut [u8]) {
        buf[0..8].copy_from_slice(&self.magic);
        buf[8..12].copy_from_slice(&self.page_size.to_le_bytes());
        buf[12..16].copy_from_slice(&self.root.to_le_bytes());
        buf[16..20].copy_from_slice(&self.freelist_head.to_le_bytes());
    }
    pub fn read_from(buf: &[u8]) -> Result<Self> {
        if buf.len() < 20 {
            return Err(Error::Corrupt("meta page too short".to_string()));
        }
        if !Self::is_initialized(buf) {
            return Err(Error::Corrupt("bad magic:not a database file".to_string()));
        }
        let page_size = u32::from_le_bytes(buf[8..12].try_into().unwrap());
        if page_size as usize != PAGE_SIZE {
            return Err(Error::Corrupt(format!(
                "page size mismatch: file {page_size}, expected {PAGE_SIZE}"
            )));
        }
        let root = u32::from_le_bytes(buf[12..16].try_into().unwrap());
        let freelist_head = u32::from_le_bytes(buf[16..20].try_into().unwrap());
        Ok(Self {
            magic: MAGIC,
            page_size,
            root,
            freelist_head,
        })
    }
}
