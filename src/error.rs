use crate::pager::PageNo;

#[derive(Debug)]
pub enum Error {
    PageOutOfRange(PageNo),
    DoubleFree(PageNo),
    InvalidNodeType(u8),
    DuplicateKey(i64),
    KeyNotFound(i64),
    Corrupt(String),
    PayloadTooLarge,
    AlreadyInitialized,
}
pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::PageOutOfRange(n) => write!(f, "page {} out of range", n),
            Error::DoubleFree(n) => write!(f, "page {} double-freed", n),
            Error::InvalidNodeType(n) => write!(f, "invalid node type {}", n),
            Error::DuplicateKey(n) => write!(f, "Key {} already exists", n),
            Error::KeyNotFound(n) => write!(f, "Key {} is not found", n),
            Error::Corrupt(n) => write!(f, "{}", n),
            Error::PayloadTooLarge => write!(f, "page is full todo splitting"),
            Error::AlreadyInitialized => write!(f, "Database is already initialized"),
        }
    }
}
impl std::error::Error for Error {}
