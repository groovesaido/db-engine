use crate::{btree::BTree, error::Error, pager::memory::MemoryPager};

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
    assert!(matches!(t.insert(2, &big), Err(Error::PageFull)));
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
            Err(Error::PageFull) => break,
            Err(e) => panic!("unexpected:{e:?}"),
        }
    }
    assert!(k > 0);
    for i in 0..k {
        assert!(t.get(i).unwrap().is_some());
    }
}
