use std::collections::BTreeMap;

use crate::{
    btree::{
        BTree,
        helpers::{build_internal, internal_entry, read_cells, read_internal, split_internal},
        nodeheader::{HEADER_SIZE, NodeHeader, NodeType},
    },
    error::Error,
    pager::{PAGE_SIZE, Page, PageNo, Pager, memorypager::MemoryPager},
    tests::btree::{check_page_invariants, leaf_capacity},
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

pub fn assert_matches_model<P: Pager>(t: &mut BTree<'_, P>, model: &BTreeMap<i64, Vec<u8>>) {
    let got: Vec<_> = t.iter().unwrap().map(|r| r.unwrap()).collect();
    let want: Vec<_> = model.iter().map(|(k, v)| (*k, v.clone())).collect();
    assert_eq!(got.len(), want.len());
    assert!(got == want, "iteration differs from model");
}

pub fn check_tree<P: Pager>(t: &mut BTree<'_, P>) -> usize {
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

fn height<P: Pager>(t: &mut BTree<P>) -> usize {
    let mut no = t.root();
    let mut d = 1;
    loop {
        let p = t.pager().read_page(no).unwrap();
        let h = NodeHeader::read_from(p.as_slice()).unwrap();
        if h.node_type == NodeType::Leaf {
            return d;
        }
        no = if h.num_cells > 0 {
            internal_entry(&p, 0).0
        } else {
            h.right_sibling
        };
        d += 1;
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

        //verify root
        assert_eq!(t.root(), root);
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

fn run_sequence(keys: impl Iterator<Item = i64>) {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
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
fn ascending_10k() {
    run_sequence(0..10_000i64);
}
#[test]
fn descending_10k() {
    run_sequence((0..10_000i64).rev());
}

#[test]
fn height_grows_one_level_at_a_time() {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    assert_eq!(height(&mut t), 1);
    let cap = leaf_capacity(900);
    let mut h = 1;
    let mut grew_at = vec![];
    for k in 0..500i64 {
        t.insert(k, &[0u8; 900]).unwrap();
        let nh = height(&mut t);
        assert!(nh == h || nh == h + 1, "height jumped form {h} to {nh}");
        if nh > h {
            grew_at.push((k as usize + 1, nh));
            h = nh
        }
    }
    assert_eq!(grew_at[0], (cap + 1, 2));
    assert!(h >= 4);
    assert_eq!(check_tree(&mut t), h)
}

#[test]
fn internal_split_layout_and_bytes() {
    let entries = vec![(10, 100), (11, 200), (12, 300), (13, 400), (14, 500)];
    let s = split_internal(&entries, 15);
    assert_eq!(s.left, vec![(10, 100), (11, 200)]);
    assert_eq!(s.left_rightmost, 12);
    assert_eq!(s.promoted, 300);
    assert_eq!(s.right, vec![(13, 400), (14, 500)]);
    assert_eq!(s.right_rightmost, 15);

    let page = build_internal(&s.left, s.left_rightmost);
    let d = page.as_slice();
    assert_eq!(d[0], NodeType::Internal as u8); //nodetype
    assert_eq!(&d[1..3], &2u16.to_le_bytes()); //numcells
    assert_eq!(&d[3..5], &((HEADER_SIZE + 2 * 12) as u16).to_le_bytes()); //free_start
    assert_eq!(&d[5..7], &(PAGE_SIZE as u16).to_le_bytes()); //free_end
    assert_eq!(&d[7..11], &12u32.to_le_bytes()); //rightmost
    assert_eq!(&d[11..15], &10u32.to_le_bytes()); //child
    assert_eq!(&d[15..23], &100i64.to_le_bytes()); //separator
    assert_eq!(&d[23..27], &11u32.to_le_bytes()); //child
    assert_eq!(&d[27..35], &200i64.to_le_bytes()); //separator
}

fn cascade_to_height(keys: impl Iterator<Item = i64>) {
    let mut pager = MemoryPager::new();
    let mut t = BTree::create(&mut pager).unwrap();
    let root = t.root();
    let mut model = BTreeMap::new();
    let mut h = 1;
    for k in keys {
        t.insert(k, &[7u8; 900]).unwrap();
        model.insert(k, vec![7u8; 900]);
        let nh = height(&mut t);
        assert!(nh <= h + 1);
        h = nh;
        if h == 4 {
            break;
        }
    }
    assert_eq!(h, 4, "never reached height 4");
    assert_eq!(t.root(), root);
    assert_eq!(check_tree(&mut t), 4);
    for (k, v) in &model {
        assert_eq!(t.get(*k).unwrap().as_deref(), Some(v.as_slice()));
    }
    assert_matches_model(&mut t, &model);
}
#[test]
fn cascade_righmost_spine() {
    cascade_to_height(0..10_000i64);
}
#[test]
fn cascade_leftmost_spine() {
    cascade_to_height((0..10_000i64).rev());
}
