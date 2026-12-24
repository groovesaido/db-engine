use crate::{
    error::*,
    pager::{PageNo, Pager, metapage::MetaPage},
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
        todo!()
    }
}
