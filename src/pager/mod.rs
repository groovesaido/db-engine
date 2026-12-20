use crate::error::*;
pub mod filepager;
pub mod freelist;
pub mod memorypager;
pub mod metapage;
pub mod pageheader;
pub const PAGE_SIZE: usize = 4096; //Size of each page 4KB
pub type PageNo = u32;

#[derive(Clone)]
pub struct Page {
    data: [u8; PAGE_SIZE],
}

impl Page {
    // GETTER METHODS

    /// Creates a new page with all bytes initialized to zero.
    ///
    /// # Returns
    ///
    /// A [`Page`] containing a zero-filled byte array of size [`PAGE_SIZE`].
    ///
    /// # Notes
    ///
    /// This is commonly used when allocating new pages or resetting
    /// previously freed pages before reuse.
    pub fn zeroed() -> Self {
        Self {
            data: [0; PAGE_SIZE],
        }
    }

    /// Returns an immutable slice of the page's underlying byte data.
    ///
    /// Provides read-only access to the page contents without transferring
    /// ownership of the data.
    ///
    /// # Returns
    ///
    /// A byte slice (`&[u8]`) containing the entire page data.
    pub fn as_slice(&self) -> &[u8] {
        &self.data
    }

    /// Returns a mutable slice of the page's underlying byte data.
    ///
    /// Provides read and write access to the page contents, allowing
    /// callers to modify individual bytes without transferring ownership
    /// of the underlying data.
    ///
    /// # Returns
    ///
    /// A mutable byte slice (`&mut [u8]`) containing the entire page data.
    pub fn as_slice_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    // READERS METHODS (liitle endian)

    /// Reads a 16-bit unsigned integer from the page at the specified byte offset.
    ///
    /// Interprets the two bytes at the given offset as a little-endian
    /// integer.
    ///
    /// # Arguments
    ///
    /// * `offset` - The byte offset from which to begin reading.
    ///
    /// # Returns
    ///
    /// The decoded `u16` value.
    ///
    /// # Panics
    ///
    /// Panics if the specified offset does not allow reading two bytes
    /// within the page boundaries.
    pub fn read_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes(self.data[offset..offset + 2].try_into().unwrap())
    }

    /// Reads a 32-bit unsigned integer from the page at the specified byte offset.
    ///
    /// Interprets the four bytes starting at the given offset as a
    /// little-endian integer.
    ///
    /// # Arguments
    ///
    /// * `offset` - The byte offset from which to begin reading.
    ///
    /// # Returns
    ///
    /// The decoded `u32` value.
    ///
    /// # Panics
    ///
    /// Panics if the specified offset does not allow reading four bytes
    /// within the page boundaries.
    pub fn read_u32(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.data[offset..offset + 4].try_into().unwrap())
    }

    // WRITERS MTD

    /// Writes a 16-bit unsigned integer to the page at the specified byte offset.
    ///
    /// Encodes the value as little-endian bytes and copies them into
    /// the page starting at the given offset.
    ///
    /// # Arguments
    ///
    /// * `offset` - The byte offset at which to begin writing.
    /// * `val` - The `u16` value to write.
    ///
    /// # Panics
    ///
    /// Panics if the specified offset does not allow writing two bytes
    /// within the page boundaries.
    pub fn write_u16(&mut self, offset: usize, val: u16) {
        self.data[offset..offset + 2].copy_from_slice(&val.to_le_bytes());
    }

    /// Writes a 32-bit unsigned integer to the page at the specified byte offset.
    ///
    /// Encodes the value as little-endian bytes and copies them into
    /// the page starting at the given offset.
    ///
    /// # Arguments
    ///
    /// * `offset` - The byte offset at which to begin writing.
    /// * `val` - The `u32` value to write.
    ///
    /// # Panics
    ///
    /// Panics if the specified offset does not allow writing four bytes
    /// within the page boundaries.
    pub fn write_u32(&mut self, offset: usize, val: u32) {
        self.data[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
    }
}

pub trait Pager {
    /// Reads a page from the pager using its page number.
    ///
    /// Retrieves an immutable reference to the requested page without
    /// transferring ownership of the page data.
    ///
    /// # Arguments
    ///
    /// * `page_no` - The page number identifying the page to read.
    ///
    /// # Returns
    ///
    /// An immutable reference to the requested [`Page`].
    ///
    /// # Errors
    ///
    /// Returns an error if the requested page does not exist or
    /// cannot be read.
    fn read_page(&self, page_no: PageNo) -> Result<&Page>;

    /// Writes the contents of a page to the pager at the specified page number.
    ///
    /// Replaces the existing page data with a clone of the provided page.
    /// Page numbers are one-based, with page `0` reserved for the database
    /// header.
    ///
    /// # Arguments
    ///
    /// * `page_no` - The page number of the page to update.
    /// * `page` - A reference to the page containing the new data.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if the page is successfully updated.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PageOutOfRange`] if:
    /// * The page number is `0`.
    /// * The page number exceeds the number of allocated pages.
    ///
    /// # Notes
    ///
    /// This implementation updates the in-memory page collection.
    /// It does not necessarily flush the changes to persistent storage.
    fn write_page(&mut self, page_no: PageNo, page: &Page) -> Result<()>;

    /// Allocates a new page in the pager.
    ///
    /// Attempts to reuse an available page from the freelist. If a free page
    /// is found, its contents are reset to zero before being returned.
    /// Otherwise, a new zero-initialized page is appended to the page collection.
    ///
    /// # Returns
    ///
    /// The page number of the newly allocated page.
    ///
    /// # Notes
    ///
    /// Page numbers are one-based, with page `0` reserved for the database
    /// header.
    ///
    /// Reused pages are removed from the freelist and reset using
    /// [`Page::zeroed`].
    fn allocate_page(&mut self) -> Result<PageNo>;

    /// Frees an allocated page and adds it to the freelist.
    ///
    /// Resets the page contents to zero and records its page number in
    /// the freelist so that it can be reused by a future allocation.
    ///
    /// # Arguments
    ///
    /// * `page_no` - The page number of the page to free.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if the page is successfully freed.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * The page number is `0` or exceeds the number of allocated pages
    ///   (`PageOutOfRange`).
    /// * The page is already in the freelist (`DoubleFree`).
    ///
    /// # Notes
    ///
    /// Page numbers are one-based, with page `0` reserved for the database
    /// header. Freed pages are zero-initialized before being added to the
    /// freelist.
    fn free_page(&mut self, page_no: PageNo) -> Result<()>;

    /// Returns the total number of allocated pages in the pager.
    ///
    /// Includes both currently allocated pages and pages available
    /// for reuse in the freelist.
    ///
    /// # Returns
    ///
    /// The total number of pages as a `u32`.
    ///
    /// # Notes
    ///
    /// Page `0`, reserved for the database header, is not included.
    fn page_count(&self) -> u32;

    ///Reads metadata at pageNo == 0
    fn read_meta(&self) -> Result<&Page>;

    ///writes metadata at PageNo ==0
    fn write_meta(&mut self, page: &Page) -> Result<()>;
}
