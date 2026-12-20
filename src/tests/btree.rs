use crate::{
    btree::{
        BTree,
        helpers::*,
        nodeheader::{HEADER_SIZE, NodeHeader, NodeType},
    },
    error::Error,
    pager::{PAGE_SIZE, Page, Pager, memorypager::MemoryPager},
};
pub fn leaf_capacity(payload_len: usize) -> usize {
    (PAGE_SIZE - HEADER_SIZE) / (10 + payload_len + 2)
}

// SPLITTING

fn fill_one_split(t: &mut BTree<MemoryPager>, n: usize) -> Vec<i64> {
    let cap = leaf_capacity(8);
    let keys: Vec<i64> = (0..(cap + 1) as i64).map(|k| k * 10).collect();
    for &k in &keys {
        t.insert(k, &[0u8; 8]).unwrap();
    }
    keys
}
pub fn check_page_invariants(page: &Page) {
    let h = NodeHeader::read_from(&page.as_slice()).unwrap();
    assert!(h.free_end as usize <= PAGE_SIZE);
    assert!(h.free_start <= h.free_end);
    match h.node_type {
        NodeType::Leaf => {
            assert_eq!(
                h.free_start as usize,
                HEADER_SIZE + h.num_cells as usize * 2
            );
            let mut spans = vec![];
            let mut prev = i64::MIN;
            for i in 0..h.num_cells as usize {
                let off = slot(page, i);
                let (k, p) = read_cell(page, i).unwrap();
                assert!(off >= h.free_end as usize);
                assert!(i == 0 || k > prev);
                prev = k;
                spans.push((off, off + 10 + p.len()));
            }
            spans.sort();
            for w in spans.windows(2) {
                assert!(w[0].1 <= w[1].0, "cells overlap")
            }
            if let Some(last) = spans.last() {
                assert!(last.1 <= PAGE_SIZE)
            }
        }
        NodeType::Internal => {
            assert_eq!(
                h.free_start as usize,
                HEADER_SIZE + h.num_cells as usize * 12
            )
        }
    }
}
#[test]
fn insert_then_get() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    t.insert(42, b"hello").unwrap();
    assert_eq!(t.get(42).unwrap(), Some(b"hello".to_vec()));
    assert_eq!(t.get(7).unwrap(), None);
}
#[test]
fn hundred_keys_round_trip() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    for k in 0..100i64 {
        t.insert(k, &k.to_le_bytes()).unwrap();
    }
    for k in 0..100i64 {
        assert_eq!(t.get(k).unwrap(), Some(k.to_le_bytes().to_vec()));
    }
}
#[test]
fn duplicate_error_and_keeps_original() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    t.insert(42, b"hello").unwrap();
    assert!(matches!(
        t.insert(42, b"world"),
        Err(Error::DuplicateKey(42))
    ));
    assert_eq!(t.get(42).unwrap(), Some(b"hello".to_vec()));
}

#[test]
fn out_of_order_iterates_sorted() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    for k in [5, 2, 8, 1, 9] {
        t.insert(k, &k.to_le_bytes()).unwrap();
    }
    let keys: Vec<i64> = t.iter().unwrap().map(|r| r.unwrap().0).collect();
    assert_eq!(keys, vec![1, 2, 5, 8, 9])
}

#[test]
fn oversized_payload_rejected_tree_unchanged() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    t.insert(1, b"a").unwrap();
    let big = vec![0u8; 5 * 1024];
    //assert!(matches!(t.insert(2, &big), Err(Error::PageFull)));
    assert_eq!(t.get(2).unwrap(), None);
    assert_eq!(t.get(1).unwrap(), Some(b"a".to_vec()))
}

#[test]
fn fill_up_then_page_full() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let mut k = 0i64;
    loop {
        match t.insert(k, &[0u8; 100]) {
            Ok(()) => k += 1,
            // Err(Error::PageFull) => break,
            Err(e) => panic!("unexpected:{e:?}"),
        }
    }
    assert!(k > 0);
    for i in 0..k {
        assert!(t.get(i).unwrap().is_some());
    }
}

#[test]
fn split_at_threshold_makes_two_leaves() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let root_before = t.root();
    let cap = leaf_capacity(8);
    for k in 0..cap as i64 {
        t.insert(k * 10, &[0u8; 8]).unwrap();
    }
    let p = t.pager().read_page(root_before).unwrap();
    //still a leaf
    assert_eq!(
        NodeHeader::read_from(p.as_slice()).unwrap().node_type,
        NodeType::Leaf
    );
    t.insert(cap as i64 * 10, &[0u8; 8]).unwrap();
    let root = t.pager().read_page(root_before).unwrap();
    let h = NodeHeader::read_from(root.as_slice()).unwrap();
    assert_eq!(h.node_type, NodeType::Internal);
    assert_eq!(h.num_cells, 1);

    //children
    let (left_id, sep) = internal_entry(&root, 0);
    let right_id = h.right_sibling;
    let left = read_cells(&t.pager().read_page(left_id).unwrap()).unwrap();
    let right = read_cells(&t.pager().read_page(right_id).unwrap()).unwrap();
    //right and left have equal or off by one entries
    assert!(left.len().abs_diff(right.len()) <= 1);
    //last key of left is equal to separator
    assert_eq!(left.last().unwrap().0, sep);
    //all entries satisfy the condition
    assert!(left.iter().all(|c| c.0 <= sep));
    assert!(right.iter().all(|c| c.0 > sep));
    //entries after separation equals entries before separation
    assert_eq!(left.len() + right.len(), cap + 1);
}

#[test]
fn root_stable_after_split() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let r = t.root();
    fill_one_split(&mut t, 0);
    assert_eq!(t.root(), r);
}

#[test]
fn insert_into_both_ranges_after_split() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let keys = fill_one_split(&mut t, 0);

    let low = keys[1] + 1;
    let high = keys[keys.len() - 2] + 1;
    t.insert(low, b"low").unwrap();
    t.insert(high, b"high").unwrap();
    assert_eq!(t.get(low).unwrap(), Some(b"low".to_vec()));
    assert_eq!(t.get(high).unwrap(), Some(b"high".to_vec()));
    for &k in &keys {
        assert!(t.get(k).unwrap().is_some(), "missing key:{k}")
    }
}
#[test]
fn iterate_across_leaves_sorted() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let keys = fill_one_split(&mut t, 0);
    let got: Vec<i64> = t.iter().unwrap().map(|r| r.unwrap().0).collect();
    assert_eq!(got, keys);
}

#[test]
fn differential_vs_btreemap_one_split() {
    use std::collections::BTreeMap;
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let mut model = BTreeMap::new();
    let cap = leaf_capacity(8);
    for i in 0..=cap {
        let k = ((i * 7919) % 100_003) as i64;
        t.insert(k, &k.to_le_bytes()).unwrap();
        model.insert(k, k.to_le_bytes().to_vec());
    }
    let got: Vec<(i64, Vec<u8>)> = t.iter().unwrap().map(|r| r.unwrap()).collect();
    let want: Vec<(i64, Vec<u8>)> = model.into_iter().collect();
    assert_eq!(got, want);
}

#[test]
fn page_invariants_after_split() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    fill_one_split(&mut t, 0);
    for no in 1..=3u32 {
        check_page_invariants(t.pager().read_page(no).unwrap());
    }
}
