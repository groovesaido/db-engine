use crate::btree::nodeheader::*;
use crate::error::*;
use crate::pager::{PAGE_SIZE, Page, PageNo};

/*                                HELPER   METHODS            */
pub fn slot(page: &Page, i: usize) -> usize {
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

pub fn search(page: &Page, key: i64, n: usize) -> std::result::Result<usize, usize> {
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
pub fn leaf_insert(page: &mut Page, idx: usize, key: i64, payload: &[u8]) -> Result<bool> {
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

pub fn read_cell(page: &Page, i: usize) -> Result<(i64, Vec<u8>)> {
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

pub fn build_leaf(cells: &[(i64, Vec<u8>)], right_sibling: PageNo) -> Page {
    let mut page = Page::zeroed();
    let mut free_end = PAGE_SIZE;
    for (i, (k, p)) in cells.iter().enumerate() {
        let size = 10 + p.len();
        free_end -= size;
        //write key
        page.as_slice_mut()[free_end..free_end + 8].copy_from_slice(&k.to_le_bytes());
        //write payload len
        page.as_slice_mut()[free_end + 8..free_end + 10]
            .copy_from_slice(&(p.len() as u16).to_le_bytes());
        //write payload
        page.as_slice_mut()[free_end + 10..size + free_end].copy_from_slice(p);
        let s = HEADER_SIZE + i * 2;
        //write slots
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

pub fn build_internal(entries: &[(u32, i64)], right_most: PageNo) -> Page {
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

pub fn split_index(cells: &[(i64, Vec<u8>)]) -> usize {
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
/// Determines which child page to traverse when searching an internal node.
///
/// Iterates through the node's separator keys to find the appropriate
/// child for the given key. If the key is less than or equal to a
/// separator key, returns the page number of the child associated
/// with that separator. If no separator matches, returns the
/// rightmost child referenced by the node's `right_sibling` field.
///
/// # Arguments
///
/// * `page` - The internal node page containing the child pointers
///   and separator keys.
/// * `h` - The header of the internal node, containing its metadata
///   and number of entries.
/// * `key` - The key used to determine which child page to traverse.
///
/// # Returns
///
/// The [`PageNo`] of the child page that should be searched.
///
/// # Errors
///
/// Returns an error if the function cannot determine a valid child
/// page.
///
/// # Notes
///
/// Internal entries are stored as a 4-byte child page number followed
/// by an 8-byte separator key (12 bytes per entry).
///
/// The separator keys define the key ranges of their respective
/// child pages.
pub fn child_for(page: &Page, h: &NodeHeader, key: i64) -> Result<PageNo> {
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

///returns entry of an internal node
pub fn internal_entry(page: &Page, i: usize) -> (u32, i64) {
    // collect entries of internal node
    let o = HEADER_SIZE + 12 * i;
    let child = u32::from_le_bytes(page.as_slice()[o..o + 4].try_into().unwrap());
    let key = i64::from_le_bytes(page.as_slice()[o + 4..o + 12].try_into().unwrap());
    (child, key)
}
///internal node capacity

pub fn read_internal(page: &Page) -> Result<(Vec<(u32, i64)>, u32)> {
    //header data
    let h = NodeHeader::read_from(page.as_slice())?;
    //make sure its internal node
    if h.node_type != NodeType::Internal {
        return Err(Error::Corrupt("expected internal node".to_string()));
    }
    //make sure its in bound
    let n = h.num_cells as usize;
    if HEADER_SIZE + n * 12 > PAGE_SIZE {
        return Err(Error::Corrupt("internal cells out of bounds".to_string()));
    }
    //retrieve entry data (child,key)
    let entries = (0..n).map(|i| internal_entry(page, i)).collect();
    //return (entries,righ_sibling) the node
    Ok((entries, h.right_sibling))
}

pub struct InternaSplit {
    pub left: Vec<(u32, i64)>,
    pub left_rightmost: PageNo,
    pub promoted: i64,
    pub right: Vec<(u32, i64)>,
    pub right_rightmost: PageNo,
}

pub fn split_internal(entries: &[(u32, i64)], rightmost: PageNo) -> InternaSplit {
    let mid = entries.len() / 2;
    InternaSplit {
        left: entries[..mid].to_vec(),
        left_rightmost: entries[mid].0,
        promoted: entries[mid].1,
        right: entries[mid + 1..].to_vec(),
        right_rightmost: rightmost,
    }
}
