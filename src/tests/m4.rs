use std::collections::BTreeMap;

use crate::{
    btree::{
        BTree,
        helpers::{read_cells, read_internal},
        nodeheader::{NodeHeader, NodeType},
    },
    pager::{PageNo, Pager},
    tests::btree::check_page_invariants,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 << 7;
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
