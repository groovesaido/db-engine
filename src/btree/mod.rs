pub mod helpers;
pub mod nodeheader;

use crate::btree::helpers::*;
use crate::btree::nodeheader::*;
use crate::error::*;
use crate::pager::*;

const MAX_PAYLOAD: usize = PAGE_SIZE / 4;
const INTERNAL_CAP: usize = (PAGE_SIZE - HEADER_SIZE) / 12;
pub struct BTree<'a, P: Pager> {
    pager: &'a mut P,
    root: PageNo,
}

pub struct Iter<'t, 'a, P: Pager> {
    tree: &'t mut BTree<'a, P>,
    page: Page,
    num_cell: usize,
    next: usize,
    next_leaf: PageNo,
}

impl<'a, P: Pager> BTree<'a, P> {
    /// Returns an immutable reference to the pager used by this B-tree.
    ///
    /// Allows read-only access to the underlying pager without transferring
    /// ownership or allowing mutation through this reference.
    ///
    /// # Returns
    ///
    /// A shared reference to the pager.
    pub fn pager(&self) -> &P {
        self.pager
    }

    /// Creates a new B-tree with an empty leaf node as its root.
    ///
    /// Allocates a new page from the pager, initializes it as an empty
    /// leaf node, and persists it to storage.
    ///
    /// # Arguments
    ///
    /// * `pager` - A mutable reference to the pager used to allocate,
    ///   read, and write pages.
    ///
    /// # Returns
    ///
    /// Returns a `Result<Self>` containing the newly created B-tree
    /// on success, or an error if page allocation or writing fails.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * A new page cannot be allocated.
    /// * The initialized root page cannot be written to storage.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// let tree = BTree::create(&mut pager)?;
    /// ```
    pub fn create(pager: &'a mut P) -> Result<Self> {
        //allocate fresh page for root
        let root_id = pager.allocate_page()?;
        //fill buf with zeros
        let mut buf = Page::zeroed();
        //write node header to buf
        NodeHeader {
            node_type: NodeType::Leaf,
            num_cells: 0,
            free_start: HEADER_SIZE as u16,
            free_end: PAGE_SIZE as u16,
            right_sibling: 0,
        }
        .write_to(&mut buf.as_slice_mut());
        //persist the buf
        pager.write_page(root_id, &buf)?;

        //return
        Ok(Self {
            pager,
            root: root_id,
        })
    }

    /// Opens an existing B-tree using the provided pager and root page.
    ///
    /// Associates the B-tree with an existing root page without allocating
    /// or modifying any pages.
    ///
    /// # Arguments
    ///
    /// * `pager` - A mutable reference to the pager used for page operations.
    /// * `root` - The page number of the B-tree's root node.
    ///
    /// # Returns
    ///
    /// A B-tree instance associated with the specified pager and root page.
    ///
    /// # Note
    ///
    /// This method assumes that the specified root page exists and contains
    /// a valid B-tree node. It does not validate the page contents.
    pub fn open(pager: &'a mut P, root: PageNo) -> Self {
        Self { pager, root }
    }

    /// Returns the page number of the B-tree's root node.
    ///
    /// # Returns
    ///
    /// The [`PageNo`] identifying the root page.
    pub fn root(&self) -> PageNo {
        self.root
    }

    /// Inserts a key-value pair into the B-tree.
    ///
    /// Searches for the leaf node where the key belongs, checks whether the
    /// key already exists, and inserts the key and its associated payload
    /// in sorted order.
    ///
    /// If the leaf node does not have enough space for the new entry, it
    /// splits the root leaf and redistributes its entries.
    ///
    /// # Arguments
    ///
    /// * `key` - The unique `i64` key to insert into the B-tree.
    /// * `payload` - A byte slice containing the value associated with the key.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if the insertion succeeds.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * The key already exists in the B-tree (`DuplicateKey`).
    /// * The target leaf page cannot be read.
    /// * The leaf node cannot be updated or persisted.
    /// * The root leaf cannot be split successfully.
    ///
    /// # Notes
    ///
    /// Keys are maintained in sorted order within leaf nodes.
    /// Duplicate keys are not allowed.
    pub fn insert(&mut self, key: i64, payload: &[u8]) -> Result<()> {
        if payload.len() > MAX_PAYLOAD {
            return Err(Error::PayloadTooLarge);
        }
        let (ancestors, leaf_no, mut page) = self.find_path(key)?;
        let n = NodeHeader::read_from(page.as_slice())?.num_cells as usize;
        match search(&page, key, n) {
            Ok(_) => Err(Error::DuplicateKey(key)),
            Err(idx) => {
                if leaf_insert(&mut page, idx, key, payload)? {
                    self.pager.write_page(leaf_no, &page)
                } else {
                    self.split_leaf(ancestors, leaf_no, &page, key, payload)
                }
            }
        }
    }

    /// Retrieves the payload associated with a given key.
    ///
    /// Searches for the leaf node containing the specified key and performs
    /// a binary search to locate the corresponding entry. If the key exists,
    /// its payload is extracted and returned as an owned byte vector.
    ///
    /// # Arguments
    ///
    /// * `key` - The key whose associated payload is being retrieved.
    ///
    /// # Returns
    ///
    /// * `Ok(Some(payload))` - If the key exists, returns its associated payload.
    /// * `Ok(None)` - If the key does not exist in the B-tree.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * The target leaf node cannot be located or read.
    /// * The node header is invalid or corrupted.
    /// * The payload extends beyond the page boundaries.
    ///
    /// # Notes
    ///
    /// The returned payload is an owned `Vec<u8>`, independent of the
    /// underlying page buffer.
    pub fn get(&mut self, key: i64) -> Result<Option<Vec<u8>>> {
        let (_no, page) = self.find_leaf(key)?;
        let buf = page.as_slice();
        //2. binary search
        let n = NodeHeader::read_from(page.as_slice())?.num_cells as usize;
        let search_result = search(&page, key, n);
        match search_result {
            Err(_) => Ok(None),
            Ok(idx) => {
                let offset = slot(&page, idx);
                let payload_length =
                    u16::from_le_bytes(buf[offset + 8..offset + 10].try_into().unwrap()) as usize;
                let start = offset + 10;
                if start > buf.len() {
                    return Err(Error::Corrupt("cell out of bound".to_string()));
                }
                if start + payload_length > buf.len() {
                    return Err(Error::Corrupt("cell out of bound".to_string()));
                }
                let payload = &buf[start..start + payload_length];
                return Ok(Some(payload.to_vec()));
            }
        }
    }

    /// Creates an iterator over the entries in the B-tree.
    ///
    /// Traverses the tree from the root node to the leftmost leaf node,
    /// then initializes an iterator that can traverse the leaf nodes
    /// in key order using their right-sibling pointers.
    ///
    /// # Returns
    ///
    /// Returns a `Result` containing an [`Iter`] initialized at the
    /// leftmost leaf node.
    ///
    /// The iterator yields the key-payload entries in ascending key order.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * A page cannot be read from the pager.
    /// * A node header cannot be read or is invalid.
    ///
    /// # Notes
    ///
    /// The iterator starts at the leftmost leaf node and uses the
    /// `right_sibling` pointer to move between subsequent leaf nodes.
    /// It does not load all entries into memory when it is created.
    pub fn iter(&mut self) -> Result<Iter<'_, 'a, P>> {
        let mut no = self.root;
        let page = loop {
            let page = self.pager.read_page(no)?;
            let h = NodeHeader::read_from(&page.as_slice())?;
            if h.node_type == NodeType::Leaf {
                break page.to_owned();
            }
            no = if h.num_cells > 0 {
                internal_entry(&page, 0).0
            } else {
                h.right_sibling
            }
        };
        let h = NodeHeader::read_from(page.as_slice())?;
        Ok(Iter {
            tree: self,
            page,
            num_cell: h.num_cells as usize,
            next: 0,
            next_leaf: h.right_sibling,
        })
    }

    /// Splits a full root leaf node into two leaf nodes and replaces
    /// the root with a new internal node.
    ///
    /// Reads the existing entries from the root leaf, inserts the new
    /// key-payload pair in sorted order, and divides the resulting entries
    /// into two leaf nodes.
    ///
    /// Allocates two new pages for the left and right leaf nodes, links
    /// the left leaf to the right leaf using its sibling pointer, and
    /// creates a new internal root containing the separator key.
    ///
    /// The original root page is preserved and overwritten with the
    /// new internal node.
    ///
    /// # Arguments
    ///
    /// * `page` - The full root leaf page to split.
    /// * `key` - The new key to insert.
    /// * `payload` - The payload associated with the new key.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if the split and all page writes succeed.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * The existing leaf entries cannot be read.
    /// * The key already exists (`DuplicateKey`).
    /// * New pages cannot be allocated.
    /// * The new leaf or internal root pages cannot be persisted.
    ///
    /// # Notes
    ///
    /// The separator key is the largest key in the left leaf.
    /// The new internal root references both child leaves.
    /// Child pages are persisted before the root page.
    pub fn split_root_leaf(&mut self, page: &Page, key: i64, payload: &[u8]) -> Result<()> {
        //store cells in vec
        let mut cells = read_cells(page)?;
        //pos for new entry return duplicate key if already in the vec
        let Err(pos) = cells.binary_search_by_key(&key, |c| c.0) else {
            return Err(Error::DuplicateKey(key));
        };
        // insert entry in pos
        cells.insert(pos, (key, payload.to_vec()));
        //split index for new leaves
        let mid = split_index(&cells);
        //allocate new pages id for leaves
        let left_id = self.pager.allocate_page()?;
        let right_id = self.pager.allocate_page()?;
        //build new leaves pages
        let left = build_leaf(&cells[..mid], right_id); //points to right_id
        let right = build_leaf(&cells[mid..], 0); //points to 0(none)
        //id for last entry in left page
        let sep = cells[mid - 1].0;
        let root = build_internal(&[(left_id, sep)], right_id);

        //persist to disk children first, parent last
        self.pager.write_page(left_id, &left)?;
        self.pager.write_page(right_id, &right)?;
        self.pager.write_page(self.root, &root)
    }

    fn split_leaf(
        &mut self,
        ancestors: Vec<PageNo>,
        leaf_no: PageNo,
        page: &Page,
        key: i64,
        payload: &[u8],
    ) -> Result<()> {
        //record the old sibling pointer to be linked to the right split leaf
        let old_sibling = NodeHeader::read_from(page.as_slice())?.right_sibling;
        let mut cells = read_cells(page)?;
        //search if the key is available if not return duplicatekeys error
        let Err(pos) = cells.binary_search_by_key(&key, |c| c.0) else {
            return Err(Error::DuplicateKey(key));
        };
        //insert the new key and payload
        cells.insert(pos, (key, payload.to_vec()));
        //split when full
        let mid = split_index(&cells);
        // if the leaf to be split is root, allocate new page otherwise reassine the page number to left
        let left_no = if leaf_no == self.root {
            self.pager.allocate_page()?
        } else {
            leaf_no
        };
        let right_no = self.pager.allocate_page()?;

        let left = build_leaf(&cells[..mid], right_no);
        let right = build_leaf(&cells[mid..], old_sibling);
        let sep = cells[mid - 1].0;
        self.pager.write_page(right_no, &right)?;
        self.pager.write_page(left_no, &left)?;
        self.insert_into_parent(ancestors, left_no, right_no, sep)
    }
    fn insert_into_parent(
        &mut self,
        mut ancestors: Vec<PageNo>,
        mut left: PageNo,
        mut right: PageNo,
        mut sep: i64,
    ) -> Result<()> {
        loop {
            //ancestors is empty meaning there is no parent meaning left was root page
            let Some(parent_no) = ancestors.pop() else {
                let root = build_internal(&[(left, sep)], right);
                return self.pager.write_page(self.root, &root);
            };
            //read the parent page to retrieve entries and rightmost sibling pointer
            let page = self.pager.read_page(parent_no)?;
            let (mut entries, mut rightmost) = read_internal(&page)?;

            //find the child that split
            if let Some(i) = entries.iter().position(|e| e.0 == left) {
                let old_key = entries[i].1;
                //replace the old separator
                entries[i] = (left, sep);

                entries.insert(i + 1, (right, old_key));
            }
            //when the split child was the right_sibling
            else if rightmost == left {
                //append the new entry and replace the right_sibling
                entries.push((left, sep));
                rightmost = right;
            } else {
                return Err(Error::Corrupt("child not found in parent".to_string()));
            }
            //checking if the parent can accomodate the new entry
            if entries.len() <= INTERNAL_CAP {
                return self
                    .pager
                    .write_page(parent_no, &build_internal(&entries, rightmost));
            }
            //if parent node overflows
            //splitting the parent node
            let mid = entries.len() / 2;
            //separator to be promoted to the grandparent node
            let promoted = entries[mid].1;

            //construct the 2 internal node
            let left_page = build_internal(&entries[..mid], entries[mid].0);
            let right_page = build_internal(&entries[mid + 1..], rightmost);

            //allocate pages
            //if parent is root allocate new page else reasign parent page
            let new_left = if parent_no == self.root {
                self.pager.allocate_page()?
            } else {
                parent_no
            };
            let new_right = self.pager.allocate_page()?;
            //write the pages
            self.pager.write_page(new_left, &left_page)?;
            self.pager.write_page(new_right, &right_page)?;

            //propagate the split upwards
            left = new_left;
            right = new_right;
            sep = promoted;
        }
    }
    /// Traverses the B-tree from the root to locate the leaf node
    /// where the specified key should be stored.
    ///
    /// Reads each internal node and uses its separator keys to determine
    /// which child page to visit. Continues until a leaf node is reached.
    ///
    /// # Arguments
    ///
    /// * `key` - The key used to determine the target leaf node.
    ///
    /// # Returns
    ///
    /// Returns a tuple containing:
    /// * `PageNo` - The page number of the located leaf node.
    /// * `Page` - An owned copy of the leaf node's page data.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// * A page cannot be read from the pager.
    /// * A node header is invalid or corrupted.
    /// * The appropriate child page cannot be determined.
    ///
    /// # Notes
    ///
    /// The method does not check whether the key exists. It only locates
    /// the leaf node where the key would be found or inserted.
    fn find_leaf(&mut self, key: i64) -> Result<(PageNo, Page)> {
        let mut no = self.root;
        loop {
            let page = self.pager.read_page(no)?.to_owned();
            let h = NodeHeader::read_from(page.as_slice())?;
            if h.node_type == NodeType::Leaf {
                return Ok((no, page));
            }
            no = child_for(&page, &h, key)?;
        }
    }
    fn find_path(&mut self, key: i64) -> Result<(Vec<PageNo>, PageNo, Page)> {
        let mut ancestors = Vec::new();
        let mut no = self.root;
        loop {
            let page = self.pager.read_page(no)?.to_owned();
            let h = NodeHeader::read_from(page.as_slice())?;
            if h.node_type == NodeType::Leaf {
                return Ok((ancestors, no, page));
            }
            ancestors.push(no);
            no = child_for(&page, &h, key)?;
        }
    }
}

impl<'t, 'a, P: Pager> Iterator for Iter<'t, 'a, P> {
    type Item = Result<(i64, Vec<u8>)>;
    fn next(&mut self) -> Option<Self::Item> {
        while self.next >= self.num_cell {
            if self.next_leaf == 0 {
                return None;
            }
            let page = match self.tree.pager.read_page(self.next_leaf) {
                Ok(p) => p,
                Err(e) => {
                    self.next_leaf = 0;
                    return Some(Err(e));
                }
            };
            let h = match NodeHeader::read_from(&page.as_slice()) {
                Ok(h) => h,
                Err(e) => {
                    self.next_leaf = 0;
                    return Some(Err(e));
                }
            };
            self.page = page.clone();
            self.num_cell = h.num_cells as usize;
            self.next = 0;
            self.next_leaf = h.right_sibling;
        }
        let i = self.next;
        self.next += 1;
        Some(read_cell(&self.page, i))
    }
}
