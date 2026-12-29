use crate::{
    error::*,
    pager::{filepager::FilePager, memorypager::MemoryPager},
};
use std::collections::BTreeMap;

use tempfile::tempdir;

use crate::{
    database::Database,
    tests::m4::{assert_matches_model, check_tree},
};

#[test]
fn create_then_reopen_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    let mut model = BTreeMap::new();
    {
        let mut db = Database::create_file(&path).unwrap();
        for i in 0..2000i64 {
            let k = (i * 7919) % 100_003;
            let v = vec![(i % 251) as u8; (i % 150) as usize];
            db.insert(k, &v).unwrap();
            model.insert(k, v);
        }
        let mut db = Database::open_file(&path).unwrap();
        for (k, v) in &model {
            assert_eq!(db.get(*k).unwrap().as_deref(), Some(v.as_slice()));
        }
        let mut t = db.tree();
        assert_matches_model(&mut t, &model);
        check_tree(&mut t);
    }
}

#[test]
fn create_twice_is_rejected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    drop(Database::create_file(&path).unwrap());
    assert!(matches!(
        Database::create_file(&path),
        Err(Error::AlreadyInitialized)
    ));
}

#[test]
fn open_empty_file_is_not_a_database() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    drop(FilePager::open(&path).unwrap()); // fresh, zeroed meta
    assert!(matches!(Database::open_file(&path), Err(Error::Corrupt(_))));
}
#[test]
fn open_rejects_wrong_magic_and_page_size() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("t.db");
    drop(Database::create_file(&path).unwrap());
    let original = std::fs::read(&path).unwrap();

    // 1. wrong page size only
    let mut bytes = original.clone();
    bytes[8..12].copy_from_slice(&8192u32.to_le_bytes());
    std::fs::write(&path, &bytes).unwrap();
    let r = Database::open_file(&path);
    assert!(
        matches!(r, Err(Error::Corrupt(_))),
        "page size case: got {:?}",
        r.as_ref().err()
    );

    // 2. wrong magic only (start again from the good bytes)
    let mut bytes = original.clone();
    bytes[0] = b'X';
    std::fs::write(&path, &bytes).unwrap();
    let r = Database::open_file(&path);
    assert!(
        matches!(r, Err(Error::Corrupt(_))),
        "magic case: got {:?}",
        r.as_ref().err()
    );
}

#[test]
fn works_on_memory_pager() {
    let mut db = Database::create(MemoryPager::new()).unwrap();
    db.insert(1, b"one").unwrap();
    assert_eq!(db.get(1).unwrap(), Some(b"one".to_vec()));
}
