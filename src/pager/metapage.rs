use crate::error::*;
use crate::pager::{PageNo, Pager};
#[derive(Default)]
pub struct MetaPage {
    pub magic: [u8; 8],
    pub page_size: u32,
    pub root: PageNo,
    pub freelist_head: PageNo,
}
impl MetaPage {
    ///create magic array filled with 0 [0;8]
    pub fn magiczeroed() -> [u8; 8] {
        [0; 8]
    }
    //serialize to bytes
    pub fn write_to(&self, buf: &mut [u8]) {
        buf[0..8].copy_from_slice(&self.magic);
        buf[8..12].copy_from_slice(&self.page_size.to_le_bytes());
        buf[12..16].copy_from_slice(&self.root.to_le_bytes());
        buf[16..20].copy_from_slice(&self.freelist_head.to_le_bytes());
    }
    pub fn read_from(buf: &[u8]) -> Result<Self> {
        Ok(Self {
            magic: buf[0..8].try_into().unwrap(),
            page_size: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            root: u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
            freelist_head: u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]),
        })
    }
}
