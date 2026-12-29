use std::{collections::BTreeMap, env::temp_dir, fs::File, vec};

use tempfile::tempdir;

use crate::{
    btree::BTree,
    error::Error,
    pager::{
        PAGE_SIZE, Page, Pager,
        filepager::FilePager,
        memorypager::MemoryPager,
        metapage::{MAGIC, MetaPage},
    },
    tests::m4::{assert_matches_model, check_tree},
};

fn page_with(byte: u8) -> Page {
    let mut p = Page::zeroed();
    p.as_slice_mut().fill(byte);
    p
}

fn contract<P: Pager>(mut p: P) {
    let base = p.page_count();
    let a = p.allocate_page().unwrap();
    let b = p.allocate_page().unwrap();
    assert_eq!((a, b), (1, 2));
    assert_eq!(p.page_count(), base + 2);

    //fresh page zeroed
    assert!(p.read_page(a).unwrap().as_slice().iter().all(|x| *x == 0));

    //write/read round trip pages don't bleend into each other
    p.write_page(a, &page_with(0xAA)).unwrap();
    p.write_page(b, &page_with(0xBB)).unwrap();
    assert!(p.read_page(a).unwrap().as_slice() == page_with(0xAA).as_slice());
    assert!(p.read_page(b).unwrap().as_slice() == page_with(0xBB).as_slice());

    //meta is separate from ordinary pages
    let magic = *b"RUSTDB\0\x01";
    let mut m = Page::zeroed();
    m.as_slice_mut()[0..8].copy_from_slice(&magic);
    p.write_meta(&m).unwrap();
    assert_eq!(&p.read_meta().unwrap().as_slice()[0..8], &magic);
    assert!(
        p.read_page(a).unwrap().as_slice() == page_with(0xAA).as_slice(),
        "read page has different output"
    );

    //guards
    assert!(matches!(p.read_page(0), Err(Error::PageOutOfRange(0))));
    assert!(matches!(
        p.write_page(0, &page_with(1)),
        Err(Error::PageOutOfRange(0))
    ));
    assert!(matches!(p.read_page(99), Err(Error::PageOutOfRange(99))));
    assert!(matches!(
        p.write_page(99, &page_with(1)),
        Err(Error::PageOutOfRange(99))
    ));
    assert!(matches!(p.free_page(0), Err(Error::PageOutOfRange(0))));
    assert!(matches!(p.free_page(99), Err(Error::PageOutOfRange(99))));
}

#[test]
fn memory_pager_contract() {
    contract(MemoryPager::new());
}

#[test]
fn file_pager_contract() {
    let dir = tempdir().unwrap();
    contract(FilePager::open(dir.path().join("t.db")).unwrap());
}

#[test]
fn allocate_extends_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    let mut p = FilePager::open(&path).unwrap();
    for _ in 0..3 {
        p.allocate_page().unwrap();
    }
    drop(p);
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        4 * PAGE_SIZE as u64
    );
}
#[test]
fn pages_and_meta_survive_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    {
        let mut p = FilePager::open(&path).unwrap();
        let a = p.allocate_page().unwrap();
        p.write_page(a, &page_with(0xAA)).unwrap();
        let mut m = Page::zeroed();
        m.as_slice_mut()[0..4].copy_from_slice(b"TEST");
        p.write_meta(&m).unwrap();
    }
    let p = FilePager::open(&path).unwrap();
    assert_eq!(p.page_count(), 2);
    assert!(p.read_page(1).unwrap().as_slice() == page_with(0xAA).as_slice());
    assert_eq!(&p.read_meta().unwrap().as_slice()[0..4], b"TEST");
}

#[test]
fn bad_length_is_rejected_not_panicked() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    std::fs::write(&path, vec![0u8; 200]).unwrap();
    assert!(matches!(FilePager::open(&path), Err(Error::Corrupt(_))));
}

fn freelist_behaviour<P: Pager>(mut p: P) {
    let a = p.allocate_page().unwrap();
    let b = p.allocate_page().unwrap();
    let c = p.allocate_page().unwrap();
    let count = p.page_count();

    p.write_page(b, &page_with(0xEE)).unwrap();
    p.free_page(b).unwrap();
    p.free_page(a).unwrap();

    //LIFO reuse
    assert_eq!(p.allocate_page().unwrap(), a);
    assert_eq!(p.allocate_page().unwrap(), b);
    assert_eq!(p.page_count(), count);
    assert!(p.read_page(b).unwrap().as_slice().iter().all(|x| *x == 0));

    //freelist empty again
    assert_eq!(p.allocate_page().unwrap(), c + 1)
}

#[test]
fn file_freelist() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    freelist_behaviour(FilePager::open(&path).unwrap());
}

#[test]
fn file_freelist_survives_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    {
        let mut p = FilePager::open(&path).unwrap();
        let a = p.allocate_page().unwrap();
        let b = p.allocate_page().unwrap();
        p.free_page(a).unwrap();
        p.free_page(b).unwrap();
    }
    let mut p = FilePager::open(&path).unwrap();
    let count = p.page_count();
    assert_eq!(p.allocate_page().unwrap(), 2);
    assert_eq!(p.allocate_page().unwrap(), 1);
    assert_eq!(p.page_count(), count);
}

#[test]
fn btree_survives_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    let mut model = BTreeMap::new();
    let root;
    {
        let mut pager = FilePager::open(&path).unwrap();
        root = { BTree::create(&mut pager).unwrap().root() };
        let mut m = Page::zeroed();
        MetaPage {
            page_size: PAGE_SIZE as u32,
            root,
            freelist_head: 0,
            magic: MAGIC,
        }
        .write_to(&mut m.as_slice_mut());
        pager.write_meta(&m).unwrap();
        let mut t = BTree::open(&mut pager, root);
        for i in 0..3000i64 {
            let k = (i * 7919) % 100_003 - 50_000;
            let payload = vec![(i % 251) as u8; (1 % 200) as usize];
            t.insert(k, &payload).unwrap();
            model.insert(k, payload);
        }
    }
    let mut pager = FilePager::open(&path).unwrap();
    let meta = MetaPage::read_from(pager.read_meta().unwrap().as_slice()).unwrap();
    assert_eq!(meta.root, root);

    let mut t = BTree::open(&mut pager, meta.root);
    for (k, v) in &model {
        assert_eq!(t.get(*k).unwrap().as_deref(), Some(v.as_slice()));
    }
    assert_matches_model(&mut t, &model);
    check_tree(&mut t);

    for k in 100_000..100_500i64 {
        t.insert(k, b"after").unwrap();
        model.insert(k, b"after".to_vec());
    }
    assert_matches_model(&mut t, &model);
    check_tree(&mut t);
}

fn run_sequence<P: Pager>(pager: &mut P, keys: impl Iterator<Item = i64>) {
    let mut t = BTree::create(pager).unwrap();
    let root = t.root();
    let mut model: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
    for (i, k) in keys.enumerate() {
        let payload = vec![(i % 251) as u8; 400];
        t.insert(k, &payload).unwrap();
        model.insert(k, payload);
        assert_eq!(t.root(), root);
        assert!(t.get(k).unwrap().is_some());
        if (i + 1) % 100 == 0 {
            assert_matches_model(&mut t, &model);
        }
    }
    check_tree(&mut t);
    assert_matches_model(&mut t, &model);
}
#[test]
fn ascending_10k_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    let mut p = FilePager::open(&path).unwrap();
    run_sequence(&mut p, 0..10_000);
}
