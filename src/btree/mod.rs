pub mod nodeheader;
use crate::btree::nodeheader::*;
use crate::error::*;
use crate::pager::*;
pub struct BTree<'a, P: Pager> {
    pager: &'a mut P,
    root: PageNo,
}

pub struct Iter<'t, 'a, P: Pager> {
    tree: &'t mut BTree<'a, P>,
    page: Page,
    num_cell: usize,
    next: usize,
}

impl<'a, P: Pager> BTree<'a, P> {
    ///pager
    pub fn pager(&self) -> &P {
        self.pager
    }
    ///Create a new btree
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

    ///opens the btree
    pub fn open(pager: &'a mut P, root: PageNo) -> Self {
        Self { pager, root }
    }

    ///return the root node
    pub fn root(&self) -> PageNo {
        self.root
    }

    /// insert into btree
    pub fn insert(&mut self, key: i64, payload: &[u8]) -> Result<()> {
        //1.Read root page
        let mut page = self.pager.read_page(self.root)?.to_owned();

        //2.header
        let header = NodeHeader::read_from(page.as_slice())?;
        let n = header.num_cells as usize;

        //3.binary search
        let search_result = search(&page, key, n);
        match search_result {
            Ok(_) => Err(Error::DuplicateKey(key)),
            Err(idx) => {
                if leaf_insert(&mut page, idx, key, payload)? {
                    //persist the data
                    self.pager.write_page(self.root, &page)
                } else {
                    //splitting
                    return self.split_root_leaf(&page, key, payload);
                }
            }
        }
    }
    ///Get a payload from a key
    pub fn get(&mut self, key: i64) -> Result<Option<Vec<u8>>> {
        //1.read root page
        let page = self.pager.read_page(self.root)?;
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
    ///Iterate through each key
    pub fn iter(&mut self) -> Result<Iter<'_, 'a, P>> {
        let root = self.root;
        let page = self.pager.read_page(root)?.to_owned();
        let h = NodeHeader::read_from(page.as_slice())?;
        Ok(Iter {
            tree: self,
            page,
            num_cell: h.num_cells as usize,
            next: 0,
        })
    }
    ///split root leaf into 2 leafs and and convert root to internal node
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

    ///Traverses the tree from root to leaf node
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
}

impl<'t, 'a, P: Pager> Iterator for Iter<'t, 'a, P> {
    type Item = Result<(i64, Vec<u8>)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.num_cell {
            return None;
        }
        let i = self.next;
        self.next += 1;
        Some(read_cell(&self.page, i))
    }
}

/*                                HELPER   METHODS            */
fn slot(page: &Page, i: usize) -> usize {
    //access pointer to key positin
    let pointer = HEADER_SIZE + i * 2;
    let page = page.as_slice();
    u16::from_le_bytes([page[pointer], page[pointer + 1]]) as usize
}

fn key_at(page: &Page, i: usize) -> i64 {
    let offset = slot(page, i);
    let page = page.as_slice();
    i64::from_le_bytes(page[offset..offset + 8].try_into().unwrap())
}

fn search(page: &Page, key: i64, n: usize) -> std::result::Result<usize, usize> {
    //assign low idx o and high to n which represents number of slots
    //if key is found return Ok(idx) else return Err(idx) .
    //insertion to be placed at Err(idx) and KeyDuplicate error if key is found
    let (mut low, mut high) = (0 as usize, n);
    while low < high {
        let mid = (high + low) / 2;
        match key_at(page, mid).cmp(&key) {
            std::cmp::Ordering::Equal => return Ok(mid),
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
        }
    }
    Err(low)
}
fn leaf_insert(page: &mut Page, idx: usize, key: i64, payload: &[u8]) -> Result<bool> {
    let buf = page.as_slice_mut();
    let mut h = NodeHeader::read_from(&buf).unwrap();
    let cell_size = 8 + 2 + payload.len();

    //check for free space availability
    if ((h.free_end - h.free_start) as usize) < (cell_size + 2) {
        return Ok(false);
    }
    //available cell to store our data
    let offset = h.free_end as usize - cell_size;
    //8 bytes for key
    buf[offset..offset + 8].copy_from_slice(&key.to_le_bytes());
    //2 bytes for payload_lenght
    buf[offset + 8..offset + 10].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    //remaining for payload var
    buf[offset + 10..offset + cell_size].copy_from_slice(&payload);

    //shift slots right to accomodate the new slot at index idx
    // slots pos from ins to end
    let ins = HEADER_SIZE + idx * 2;
    let end = HEADER_SIZE + h.num_cells as usize * 2;

    buf.copy_within(ins..end, ins + 2);

    //write the new slot(pointer to cell)
    buf[ins..ins + 2].copy_from_slice(&(offset as u16).to_le_bytes());

    //update the nodeheader
    h.num_cells += 1;
    h.free_start += 2;
    h.free_end = offset as u16;
    h.write_to(buf);
    Ok(true)
}

fn read_cell(page: &Page, i: usize) -> Result<(i64, Vec<u8>)> {
    let off = slot(page, i);
    if off + 10 > page.as_slice().len() {
        return Err(Error::Corrupt("cell out of bound".to_string()));
    }
    let key = i64::from_le_bytes(page.as_slice()[off..off + 8].try_into().unwrap());
    let len = u16::from_le_bytes([page.as_slice()[off + 8], page.as_slice()[off + 9]]) as usize;
    let end = off + 10 + len;
    if end > page.as_slice().len() {
        return Err(Error::Corrupt("cell out of bound".to_string()));
    }
    Ok((key, page.as_slice()[off + 10..end].to_vec()))
}

pub fn read_cells(page: &Page) -> Result<Vec<(i64, Vec<u8>)>> {
    let n = NodeHeader::read_from(page.as_slice())?.num_cells as usize;
    (0..n).map(|i| read_cell(page, i)).collect()
}

fn build_leaf(cells: &[(i64, Vec<u8>)], right_sibling: PageNo) -> Page {
    let mut page = Page::zeroed();
    let mut free_end = PAGE_SIZE;
    for (i, (k, p)) in cells.iter().enumerate() {
        let size = 10 + p.len();
        free_end -= size;
        page.as_slice_mut()[free_end..free_end + 8].copy_from_slice(&k.to_le_bytes());
        page.as_slice_mut()[free_end + 8..free_end + 10]
            .copy_from_slice(&(p.len() as u16).to_le_bytes());
        page.as_slice_mut()[free_end + 10..size + free_end].copy_from_slice(p);
        let s = HEADER_SIZE + i * 2;
        page.as_slice_mut()[s..s + 2].copy_from_slice(&(free_end as u16).to_le_bytes());
    }
    debug_assert!(free_end >= HEADER_SIZE + cells.len() * 2);
    NodeHeader {
        node_type: NodeType::Leaf,
        num_cells: cells.len() as u16,
        free_start: ((HEADER_SIZE + cells.len() * 2) as u16),
        free_end: free_end as u16,
        right_sibling,
    }
    .write_to(page.as_slice_mut());
    page
}

fn build_internal(entries: &[(u32, i64)], right_most: PageNo) -> Page {
    let mut page = Page::zeroed();
    let free_end = PAGE_SIZE as u16;
    for (i, (child, key)) in entries.iter().enumerate() {
        let off = HEADER_SIZE + i * 12;
        page.as_slice_mut()[off..off + 4].copy_from_slice(&child.to_le_bytes());
        page.as_slice_mut()[off + 4..off + 12].copy_from_slice(&key.to_le_bytes());
    }
    NodeHeader {
        node_type: NodeType::Internal,
        num_cells: entries.len() as u16,
        free_start: (HEADER_SIZE + entries.len() * 12) as u16,
        free_end,
        right_sibling: right_most,
    }
    .write_to(page.as_slice_mut());
    page
}

fn split_index(cells: &[(i64, Vec<u8>)]) -> usize {
    let total: usize = cells.iter().map(|(_, p)| 12 + p.len()).sum();
    let mut acc = 0;
    for (i, (_, p)) in cells.iter().enumerate() {
        acc += 12 + p.len();
        if acc * 2 >= total {
            return (i + 1).clamp(1, cells.len());
        }
    }
    cells.len() - 1
}

fn child_for(page: &Page, h: &NodeHeader, key: i64) -> Result<PageNo> {
    for i in 0..h.num_cells as usize {
        let off = HEADER_SIZE + 12 * i;
        let sep = i64::from_le_bytes(page.as_slice()[off + 4..off + 12].try_into().unwrap());
        if key <= sep {
            return Ok(u32::from_le_bytes(
                page.as_slice()[off..off + 4].try_into().unwrap(),
            ));
        }
    }
    Ok(h.right_sibling)
}

pub fn leaf_capacity(payload_len: usize) -> usize {
    (PAGE_SIZE - HEADER_SIZE) / (10 + payload_len + 2)
}

pub fn internal_entry(page: &Page, i: usize) -> (u32, i64) {
    let o = HEADER_SIZE + 12 * i;
    let child = u32::from_le_bytes(page.as_slice()[o..o + 4].try_into().unwrap());
    let key = i64::from_le_bytes(page.as_slice()[o + 4..o + 12].try_into().unwrap());
    (child, key)
}
