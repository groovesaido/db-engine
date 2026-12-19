use std::collections::BTreeMap;

use crate::{
    btree::{
        BTree,
        helpers::{read_cells, read_internal},
        nodeheader::{NodeHeader, NodeType},
    },
    error::Error,
    pager::{PageNo, Pager, memory::MemoryPager},
    tests::btree::check_page_invariants,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn assert_matches_model<P: Pager>(t: &mut BTree<'_, P>, model: &BTreeMap<i64, Vec<u8>>) {
    let got: Vec<_> = t.iter().unwrap().map(|r| r.unwrap()).collect();
    let want: Vec<_> = model.iter().map(|(k, v)| (*k, v.clone())).collect();
    assert_eq!(got.len(), want.len());
    assert!(got == want, "iteration differs from model");
}

fn check_tree<P: Pager>(t: &mut BTree<'_, P>) -> usize {
    let mut leaves = vec![];
    let mut depths = vec![];
    let root = t.root();
    walk(t, root, None, None, 1, &mut leaves, &mut depths);
    assert!(
        depths.iter().all(|d| *d == depths[0]),
        "leaves at different depths"
    );
    for i in 0..leaves.len() {
        let expected = leaves.get(i + 1).map(|l| l.0).unwrap_or(0);
        assert_eq!(
            leaves[i].1, expected,
            "broken sibling chain at leaf{}",
            leaves[i].0
        );
    }
    depths[0]
}

fn walk<P: Pager>(
    t: &mut BTree<'_, P>,
    no: PageNo,
    lo: Option<i64>,
    hi: Option<i64>,
    depth: usize,
    leaves: &mut Vec<(PageNo, u32)>,
    depths: &mut Vec<usize>,
) {
    let page = t.pager().read_page(no).unwrap();
    check_page_invariants(page);
    let h = NodeHeader::read_from(page.as_slice()).unwrap();
    match h.node_type {
        NodeType::Leaf => {
            for (k, _) in read_cells(page).unwrap() {
                if let Some(lo) = lo {
                    assert!(k > lo, "page {no}:key {k} <= lower bound{lo}");
                }
                if let Some(hi) = hi {
                    assert!(k <= hi, "page {no}:key {k} > upper bound{hi}");
                }
            }
            leaves.push((no, h.right_sibling));
            depths.push(depth);
        }
        NodeType::Internal => {
            let (entries, rightmost) = read_internal(page).unwrap();
            assert!(!entries.is_empty(), "page {no}:empty internal node");
            let mut prev = lo;
            for &(child, sep) in &entries {
                if let Some(p) = prev {
                    assert!(sep > p, "page {no}: separator not increasing");
                }
                if let Some(hi) = hi {
                    assert!(sep <= hi, "page {no}: separator above parent bound");
                }
                walk(t, child, prev, hi, depth + 1, leaves, depths);
                prev = Some(sep);
            }
            walk(t, rightmost, prev, hi, depth + 1, leaves, depths);
        }
    }
}

#[test]

fn random_10k_differential() {
    //initialization
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let root = t.root();
    let mut model: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let mut n = 0;

    while n < 10_000 {
        //generate random key
        let k = rng.next() as i64;
        //duplicate key check
        if model.contains_key(&k) {
            assert!(matches!(t.insert(k, b"x"), Err(Error::DuplicateKey(_))));
            continue;
        }
        //variable sized payload
        let len = (rng.next() % 300) as usize;
        let payload = vec![(k & 0xff) as u8; len];
        //insert
        t.insert(k, &payload).unwrap();
        model.insert(k, payload);
        n += 1;

        //verify payload
        assert_eq!(t.get(k).unwrap().as_deref(), Some(model[&k].as_slice()));

        //verify logical and structural correctness after 100 insertions
        if n % 100 == 0 {
            assert_matches_model(&mut t, &model);
            check_tree(&mut t);
        }
    }
    //verify every record
    for (k, v) in &model {
        assert_eq!(t.get(*k).unwrap().as_deref(), Some(v.as_slice()));
    }
}
