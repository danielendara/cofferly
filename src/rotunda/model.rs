//! Rotunda layouts: identifiers, combinatorics, generation, entry and canonical encoding.
//!
//! A layout places `k` distinct catalog objects on `k` distinct pedestals. Order does not
//! matter. The canonical form is ASCII, with placements in ascending pedestal order:
//!
//! ```text
//! coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map
//! ```
//!
//! The pedestal numbering, the alcove and tier order, and this encoding are a file format:
//! changing any of them needs a new format version.

use rand::{rngs::SysRng, TryRng};
use std::fmt::Write as _;
use zeroize::{Zeroize, Zeroizing};

use crate::story;

pub const PEDESTALS: u32 = 36;
/// Equal to `story::CATALOG.len()`; checked by a test.
pub const OBJECTS: u32 = 30;
pub const K_MIN: u8 = 4;
pub const K_DEFAULT: u8 = 4;
pub const K_MAX: u8 = 7;
/// Most layouts a parent may choose between when a vault is set up.
pub const MAX_ENROLLMENT_CANDIDATES: u128 = 3;

/// Frozen order: the index is part of the pedestal number.
pub const ALCOVES: [&str; 12] = [
    "Amber Arch",
    "Cobalt Gate",
    "Jade Fountain",
    "Crimson Door",
    "Silver Window",
    "Violet Stair",
    "Copper Bell",
    "Ivory Column",
    "Teal Mirror",
    "Scarlet Banner",
    "Golden Wheel",
    "Indigo Clock",
];
/// Frozen order: the index is part of the pedestal number.
pub const TIERS: [&str; 3] = ["Floor", "Altar", "Spire"];

const PREFIX: &str = "coffer-rotunda-v1:";
/// Longer than any canonical form, so building one never reallocates and leaves a copy.
const CANONICAL_CAPACITY: usize = 128;

/// Number of ways to choose `k` of `n`. Exact: each step divides a product of consecutive
/// integers.
const fn comb(n: u32, k: u32) -> u128 {
    let mut result = 1u128;
    let mut i = 0;
    while i < k {
        result = result * (n - i) as u128 / (i + 1) as u128;
        i += 1;
    }
    result
}

/// Number of ordered samples of `k` from `n` without replacement.
const fn perm(n: u32, k: u32) -> u128 {
    let mut result = 1u128;
    let mut i = 0;
    while i < k {
        result *= (n - i) as u128;
        i += 1;
    }
    result
}

/// Number of distinct layouts with `k` placements.
pub const fn space(k: u8) -> u128 {
    comb(PEDESTALS, k as u32) * perm(OBJECTS, k as u32)
}

const _: () = assert!(space(K_MIN) == 38_742_996_600);
const _: () = assert!(space(K_DEFAULT) >= 1u128 << 35);
const _: () = assert!(space(K_DEFAULT) / MAX_ENROLLMENT_CANDIDATES >= 1u128 << 33);
const _: () = assert!(K_MIN <= K_DEFAULT && K_DEFAULT <= K_MAX && K_MAX <= 9);
const _: () = {
    let mut k = K_MIN;
    while k <= K_MAX {
        assert!(space(k) >= 1u128 << 35);
        k += 1;
    }
};

/// A pedestal number, `3 * alcove + tier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PedestalId(u8);

impl PedestalId {
    pub const FIRST: Self = Self(0);

    pub fn new(index: u8) -> Option<Self> {
        (u32::from(index) < PEDESTALS).then_some(Self(index))
    }

    /// Every pedestal in ascending order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..=u8::MAX).map_while(Self::new)
    }

    pub fn index(self) -> u8 {
        self.0
    }

    /// Index into `ALCOVES`.
    pub fn alcove(self) -> u8 {
        self.0 / 3
    }

    /// Index into `TIERS`.
    pub fn tier(self) -> u8 {
        self.0 % 3
    }

    /// Display name, such as `"Cobalt Gate, Altar"`.
    pub fn name(self) -> String {
        format!(
            "{}, {}",
            ALCOVES[usize::from(self.alcove())],
            TIERS[usize::from(self.tier())]
        )
    }
}

impl Zeroize for PedestalId {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

/// An object, held as its index in `story::CATALOG`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(u8);

impl ObjectId {
    pub fn from_id(id: &str) -> Option<Self> {
        let index = story::CATALOG
            .iter()
            .position(|(candidate, _)| *candidate == id)?;
        u8::try_from(index).ok().map(Self)
    }

    /// Index into `story::CATALOG`.
    pub fn index(self) -> u8 {
        self.0
    }

    /// The frozen catalog id used in the canonical encoding.
    pub fn id(self) -> &'static str {
        story::CATALOG[usize::from(self.0)].0
    }

    pub fn label(self) -> &'static str {
        story::CATALOG[usize::from(self.0)].1
    }
}

impl Zeroize for ObjectId {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

pub type Placement = (PedestalId, ObjectId);

/// A complete, valid layout in ascending pedestal order. Wiped on drop, and deliberately
/// without `Debug` so that it cannot end up in a log or panic message.
#[derive(PartialEq, Eq)]
pub struct Layout(Zeroizing<Vec<Placement>>);

impl Layout {
    /// Sorts and checks `placements`, which may be in any order.
    fn from_placements(k: u8, mut placements: Zeroizing<Vec<Placement>>) -> Result<Self, String> {
        check_k(k)?;
        if placements.len() != usize::from(k) {
            return Err(format!("a Rotunda layout must contain {k} placements"));
        }
        placements.sort_unstable();
        if placements.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("a Rotunda layout cannot use a pedestal twice".to_owned());
        }
        if placements
            .iter()
            .enumerate()
            .any(|(i, (_, object))| placements[..i].iter().any(|(_, used)| used == object))
        {
            return Err("a Rotunda layout cannot repeat an object".to_owned());
        }
        Ok(Self(placements))
    }

    pub fn placements(&self) -> &[Placement] {
        &self.0
    }

    pub fn canonical(&self) -> Result<Zeroizing<String>, String> {
        let k = u8::try_from(self.0.len()).map_err(|_| "layout too large".to_owned())?;
        let mut canonical = Zeroizing::new(String::with_capacity(CANONICAL_CAPACITY));
        write!(canonical, "{PREFIX}{k}")
            .map_err(|_| "could not encode the Rotunda layout".to_owned())?;
        for (i, (pedestal, object)) in self.0.iter().enumerate() {
            let separator = if i == 0 { ':' } else { ';' };
            write!(canonical, "{separator}{:02}={}", pedestal.0, object.id())
                .map_err(|_| "could not encode the Rotunda layout".to_owned())?;
        }
        Ok(canonical)
    }
}

fn check_k(k: u8) -> Result<(), String> {
    if (K_MIN..=K_MAX).contains(&k) {
        Ok(())
    } else {
        Err(format!(
            "a Rotunda layout must have {K_MIN} to {K_MAX} placements"
        ))
    }
}

/// Canonical bytes for `k` placements of catalog ids on pedestal numbers, given in any order.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only tests read or build canonical forms directly"
    )
)]
pub fn encode(k: u8, placements: &[(u8, &str)]) -> Result<Zeroizing<String>, String> {
    let mut parsed = Zeroizing::new(Vec::with_capacity(placements.len()));
    for &(pedestal, object) in placements {
        parsed.push((
            PedestalId::new(pedestal).ok_or("unknown Rotunda pedestal")?,
            ObjectId::from_id(object).ok_or("unknown Rotunda object")?,
        ));
    }
    Layout::from_placements(k, parsed)?.canonical()
}

/// Reads a canonical form. Accepts exactly the strings that `encode` produces.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only tests read or build canonical forms directly"
    )
)]
pub fn decode(canonical: &str) -> Result<Layout, String> {
    let layout = parse(canonical).ok_or("not a Rotunda layout")??;
    // Re-encoding refuses any other spelling, such as unsorted or unpadded placements.
    if layout.canonical()?.as_str() != canonical {
        return Err("not a Rotunda layout".to_owned());
    }
    Ok(layout)
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only tests read or build canonical forms directly"
    )
)]
fn parse(canonical: &str) -> Option<Result<Layout, String>> {
    let (k, body) = canonical.strip_prefix(PREFIX)?.split_once(':')?;
    let k = k.parse().ok()?;
    let mut placements = Zeroizing::new(Vec::with_capacity(body.split(';').count()));
    for placement in body.split(';') {
        let (pedestal, object) = placement.split_once('=')?;
        placements.push((
            PedestalId::new(pedestal.parse().ok()?)?,
            ObjectId::from_id(object)?,
        ));
    }
    Some(Layout::from_placements(k, placements))
}

/// A new layout, uniform over all `space(k)` layouts, from the system random source.
pub fn generate(k: u8) -> Result<Layout, String> {
    let mut rng = SysRng;
    generate_with(k, &mut || {
        rng.try_next_u64()
            .map_err(|err| format!("random Rotunda layout failed: {err}"))
    })
}

/// Pairs the first `k` of two independent uniform shuffles. Every layout arises from exactly
/// `k!` pairs, so the result is uniform. Do not add placement rules here: any rule makes some
/// layouts impossible.
fn generate_with(
    k: u8,
    next_u64: &mut impl FnMut() -> Result<u64, String>,
) -> Result<Layout, String> {
    check_k(k)?;
    let k_len = usize::from(k);
    let mut pedestals: Zeroizing<Vec<PedestalId>> = Zeroizing::new(PedestalId::all().collect());
    for i in 0..k_len {
        let j = i + story::sample_below(pedestals.len() - i, next_u64)?;
        pedestals.swap(i, j);
    }
    let objects = story::shuffled_ids(next_u64)?;
    let mut placements = Zeroizing::new(Vec::with_capacity(k_len));
    for (&pedestal, id) in pedestals.iter().zip(objects).take(k_len) {
        placements.push((
            pedestal,
            ObjectId::from_id(id).ok_or("unknown Rotunda object")?,
        ));
    }
    Layout::from_placements(k, placements)
}

/// A layout being entered. Every view edits one of these, and `seal` is the only way from
/// input to key bytes. Wiped on drop.
pub struct RotundaEntry {
    k: u8,
    /// In the order they were placed; `seal` sorts.
    placements: Zeroizing<Vec<Placement>>,
}

impl RotundaEntry {
    pub fn new(k: u8) -> Result<Self, String> {
        check_k(k)?;
        Ok(Self {
            k,
            // Never grows past `k`, so no unwiped copy is left behind by a reallocation.
            placements: Zeroizing::new(Vec::with_capacity(usize::from(k))),
        })
    }

    /// Puts `object` on `pedestal`, replacing what was there. Refuses an object that is on
    /// another pedestal, and a new pedestal once `k` are filled; the entry is then unchanged.
    pub fn place(&mut self, pedestal: PedestalId, object: ObjectId) -> Result<(), String> {
        if self
            .placements
            .iter()
            .any(|&(at, used)| used == object && at != pedestal)
        {
            return Err("that object is already on another pedestal".to_owned());
        }
        if let Some((_, current)) = self.placements.iter_mut().find(|(at, _)| *at == pedestal) {
            *current = object;
            return Ok(());
        }
        if self.is_complete() {
            return Err(format!("all {} objects are already placed", self.k));
        }
        self.placements.push((pedestal, object));
        Ok(())
    }

    /// Empties `pedestal`. Does nothing if it is already empty.
    pub fn clear(&mut self, pedestal: PedestalId) {
        self.placements.retain(|(at, _)| *at != pedestal);
    }

    pub fn clear_all(&mut self) {
        self.placements.zeroize();
    }

    pub fn object_at(&self, pedestal: PedestalId) -> Option<ObjectId> {
        self.placements
            .iter()
            .find(|(at, _)| *at == pedestal)
            .map(|&(_, object)| object)
    }

    pub fn placed(&self) -> usize {
        self.placements.len()
    }

    /// Whether exactly `k` objects are placed, so that `seal` succeeds.
    pub fn is_complete(&self) -> bool {
        self.placed() == usize::from(self.k)
    }

    /// The canonical bytes of the finished layout. Fails unless exactly `k` are placed.
    pub fn seal(&self) -> Result<Zeroizing<String>, String> {
        Layout::from_placements(self.k, self.placements.clone())?.canonical()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::XorShift64;
    use std::collections::HashSet;

    const GOLDEN: &str = "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map";
    const GOLDEN_PLACEMENTS: [(u8, &str); 4] =
        [(35, "map"), (3, "fox"), (20, "acorn"), (11, "lantern")];

    fn pedestal(index: u8) -> PedestalId {
        PedestalId::new(index).unwrap()
    }

    fn object(id: &str) -> ObjectId {
        ObjectId::from_id(id).unwrap()
    }

    fn seeded_layout(k: u8, rng: &mut XorShift64) -> Layout {
        generate_with(k, &mut || Ok(rng.next_u64())).unwrap()
    }

    /// Every ordering of `0..n`.
    fn orders(n: usize) -> Vec<Vec<usize>> {
        let mut all = vec![vec![]];
        for next in 0..n {
            all = all
                .iter()
                .flat_map(|order: &Vec<usize>| {
                    (0..=order.len()).map(move |at| {
                        let mut longer = order.clone();
                        longer.insert(at, next);
                        longer
                    })
                })
                .collect();
        }
        all
    }

    fn assert_every_order_seals_alike(layout: &Layout, orders: &[Vec<usize>]) -> String {
        let placements = layout.placements();
        let expected = layout.canonical().unwrap();
        for order in orders {
            let mut entry = RotundaEntry::new(u8::try_from(placements.len()).unwrap()).unwrap();
            for &i in order {
                let (pedestal, object) = placements[i];
                entry.place(pedestal, object).unwrap();
            }
            assert_eq!(*entry.seal().unwrap(), *expected, "order {order:?}");
        }
        expected.to_string()
    }

    #[test]
    fn ct_1_every_placement_order_gives_identical_bytes_and_layouts_stay_distinct() {
        let mut rng = XorShift64::new(0x0329_0001);
        let orders = orders(4);
        assert_eq!(orders.iter().collect::<HashSet<_>>().len(), 24);
        let mut layouts = HashSet::new();
        let mut encodings = HashSet::new();
        for _ in 0..10_000 {
            let layout = seeded_layout(4, &mut rng);
            encodings.insert(assert_every_order_seals_alike(&layout, &orders));
            layouts.insert(layout.placements().to_vec());
        }
        assert_eq!(layouts.len(), encodings.len());
        assert!(layouts.len() > 9_990);
    }

    #[test]
    fn ct_1_placement_order_does_not_matter_for_larger_k() {
        let mut rng = XorShift64::new(0x0329_0002);
        for k in 5..=K_MAX {
            let orders = orders(usize::from(k));
            assert_every_order_seals_alike(&seeded_layout(k, &mut rng), &orders);
        }
    }

    #[test]
    fn ct_1_closest_layouts_have_distinct_bytes() {
        let base = encode(4, &GOLDEN_PLACEMENTS).unwrap();
        // Two objects swapped, one object changed, one pedestal changed.
        for other in [
            [(35, "fox"), (3, "map"), (20, "acorn"), (11, "lantern")],
            [(35, "key"), (3, "fox"), (20, "acorn"), (11, "lantern")],
            [(34, "map"), (3, "fox"), (20, "acorn"), (11, "lantern")],
        ] {
            assert_ne!(*encode(4, &other).unwrap(), *base);
        }
    }

    #[test]
    fn ct_6_golden_layout_encoding_is_frozen() {
        assert_eq!(*encode(4, &GOLDEN_PLACEMENTS).unwrap(), GOLDEN);
        let mut entry = RotundaEntry::new(4).unwrap();
        for (at, id) in GOLDEN_PLACEMENTS {
            entry.place(pedestal(at), object(id)).unwrap();
        }
        assert_eq!(*entry.seal().unwrap(), GOLDEN);
        assert_eq!(*decode(GOLDEN).unwrap().canonical().unwrap(), GOLDEN);
    }

    #[test]
    fn ct_6_pedestal_numbers_and_names_are_frozen() {
        let names: Vec<_> = PedestalId::all().map(PedestalId::name).collect();
        assert_eq!(names.len(), 36);
        let expected = [
            "Amber Arch, Floor",
            "Amber Arch, Altar",
            "Amber Arch, Spire",
            "Cobalt Gate, Floor",
        ];
        assert_eq!(names[..4], expected);
        for (alcove, name) in [
            "Amber Arch",
            "Cobalt Gate",
            "Jade Fountain",
            "Crimson Door",
            "Silver Window",
            "Violet Stair",
            "Copper Bell",
            "Ivory Column",
            "Teal Mirror",
            "Scarlet Banner",
            "Golden Wheel",
            "Indigo Clock",
        ]
        .iter()
        .enumerate()
        {
            for (tier, tier_name) in ["Floor", "Altar", "Spire"].iter().enumerate() {
                assert_eq!(names[3 * alcove + tier], format!("{name}, {tier_name}"));
            }
        }
        assert_eq!(PedestalId::new(36), None);
        assert_eq!(pedestal(35).index(), 35);
    }

    #[test]
    fn uniformity_chi_squared_over_pedestal_and_object_marginals() {
        const LAYOUTS: u32 = 100_000;
        let mut rng = XorShift64::new(0x0329_0003);
        let mut joint = vec![[0u32; 30]; 36];
        for _ in 0..LAYOUTS {
            for (pedestal, object) in seeded_layout(4, &mut rng).placements() {
                joint[usize::from(pedestal.0)][usize::from(object.0)] += 1;
            }
        }
        let by_pedestal: Vec<u32> = joint.iter().map(|row| row.iter().sum()).collect();
        let by_object: Vec<u32> = (0..30)
            .map(|object| joint.iter().map(|row| row[object]).sum())
            .collect();
        let chi_squared = |counts: &[u32]| {
            let cells = f64::from(u32::try_from(counts.len()).unwrap());
            let expected = f64::from(LAYOUTS * 4) / cells;
            counts
                .iter()
                .map(|&count| (f64::from(count) - expected).powi(2) / expected)
                .sum::<f64>()
        };
        // Limits are the 99.99% points for 35, 29 and 1,079 degrees of freedom.
        let pedestals = chi_squared(&by_pedestal);
        assert!(pedestals < 74.9, "pedestals: {pedestals}");
        let objects = chi_squared(&by_object);
        assert!(objects < 66.2, "objects: {objects}");
        let joint = chi_squared(&joint.concat());
        assert!(joint < 1_261.0, "pedestal and object pairs: {joint}");
    }

    #[test]
    fn name_collision_no_alcove_or_tier_word_is_a_catalog_id() {
        let words: Vec<String> = ALCOVES
            .iter()
            .chain(&TIERS)
            .flat_map(|name| name.split(' '))
            .map(str::to_lowercase)
            .collect();
        assert_eq!(words.len(), 27);
        for word in &words {
            assert_eq!(story::label(word), None, "{word} is also an object");
        }
        assert_eq!(words.iter().collect::<HashSet<_>>().len(), words.len());
    }

    #[test]
    fn layout_space_matches_the_catalog_and_expected_bits() {
        assert_eq!(OBJECTS as usize, story::CATALOG.len());
        assert_eq!(PEDESTALS as usize, ALCOVES.len() * TIERS.len());
        assert!(((space(4) as f64).log2() - 35.1732).abs() < 1e-4);
        assert_eq!(space(5), 6_446_834_634_240);
        assert_eq!(space(6), 832_716_140_256_000);
        assert_eq!(space(7), 85_650_802_997_760_000);
    }

    #[test]
    fn encode_rejects_invalid_layouts() {
        let good = GOLDEN_PLACEMENTS;
        let with_last = |last| [good[0], good[1], good[2], last];
        let error = |k, placements: &[(u8, &str)]| encode(k, placements).unwrap_err();

        assert_eq!(
            error(4, &good[..3]),
            "a Rotunda layout must contain 4 placements"
        );
        assert_eq!(
            error(5, &good),
            "a Rotunda layout must contain 5 placements"
        );
        assert_eq!(
            error(4, &with_last((36, "key"))),
            "unknown Rotunda pedestal"
        );
        for id in ["Key", "key ", "", "spire"] {
            assert_eq!(error(4, &with_last((0, id))), "unknown Rotunda object");
        }
        assert_eq!(
            error(4, &with_last((0, "map"))),
            "a Rotunda layout cannot repeat an object"
        );
        assert_eq!(
            error(4, &with_last((35, "key"))),
            "a Rotunda layout cannot use a pedestal twice"
        );

        let many: Vec<(u8, &str)> = (0u8..).zip(story::CATALOG.map(|(id, _)| id)).collect();
        for k in 0..=9u8 {
            let encoded = encode(k, &many[..usize::from(k)]);
            if (K_MIN..=K_MAX).contains(&k) {
                assert!(encoded.is_ok(), "k = {k}");
            } else {
                assert_eq!(
                    encoded.unwrap_err(),
                    "a Rotunda layout must have 4 to 7 placements"
                );
                assert!(generate(k).is_err());
                assert!(RotundaEntry::new(k).is_err());
            }
        }
    }

    #[test]
    fn longest_canonical_form_fits_the_reserved_capacity() {
        let longest = PREFIX.len() + 2 + usize::from(K_MAX) * "35=lantern;".len();
        assert!(story::CATALOG.iter().all(|(id, _)| id.len() <= 7));
        assert!(longest <= CANONICAL_CAPACITY);
    }

    #[test]
    fn decode_round_trips_generated_layouts() {
        let mut rng = XorShift64::new(0x0329_0004);
        for k in K_MIN..=K_MAX {
            for _ in 0..100 {
                let layout = seeded_layout(k, &mut rng);
                assert!(decode(&layout.canonical().unwrap()).unwrap() == layout);
            }
        }
    }

    #[test]
    fn decode_accepts_only_the_canonical_spelling() {
        for text in [
            "",
            "coffer-rotunda-v1:",
            "coffer-rotunda-v1:4:",
            "coffer-rotunda-v2:4:03=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:5:03=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:3:03=fox;11=lantern;20=acorn",
            "coffer-rotunda-v1:x:03=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:04:03=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:4:3=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:4:+3=fox;11=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:4:11=lantern;03=fox;20=acorn;35=map",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;36=map",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=Map",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=fox",
            "coffer-rotunda-v1:4:03=fox;03=lantern;20=acorn;35=map",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map;",
            "coffer-rotunda-v1:4:03=fox;11=lantern;20=acorn;35=map\n",
        ] {
            assert!(decode(text).is_err(), "accepted {text:?}");
        }
    }

    #[test]
    fn entry_can_be_edited_until_sealed() {
        let mut entry = RotundaEntry::new(4).unwrap();
        assert!(entry.seal().is_err());
        entry.place(pedestal(3), object("key")).unwrap();
        entry.place(pedestal(3), object("fox")).unwrap();
        assert_eq!(entry.placed(), 1);
        assert_eq!(entry.object_at(pedestal(3)), Some(object("fox")));
        assert_eq!(object("fox").label(), "Fox");

        // An object can only be in one place, but re-placing it where it is changes nothing.
        assert!(entry.place(pedestal(4), object("fox")).is_err());
        entry.place(pedestal(3), object("fox")).unwrap();
        assert_eq!(entry.object_at(pedestal(4)), None);

        entry.place(pedestal(35), object("map")).unwrap();
        entry.place(pedestal(0), object("sun")).unwrap();
        assert!(!entry.is_complete());
        assert!(entry.seal().is_err());
        entry.place(pedestal(20), object("acorn")).unwrap();
        assert!(entry.is_complete());

        // Full: a fifth pedestal is refused, clearing one makes room again.
        assert!(entry.place(pedestal(11), object("lantern")).is_err());
        entry.clear(pedestal(0));
        entry.clear(pedestal(0));
        assert_eq!(entry.placed(), 3);
        entry.place(pedestal(11), object("lantern")).unwrap();
        assert_eq!(*entry.seal().unwrap(), GOLDEN);

        entry.clear_all();
        assert_eq!(entry.placed(), 0);
        assert!(entry.seal().is_err());
    }

    #[test]
    fn generate_reports_a_random_source_failure() {
        let failed = generate_with(4, &mut || Err("no entropy".to_owned()));
        assert_eq!(failed.err().as_deref(), Some("no entropy"));
        assert_eq!(generate(K_DEFAULT).unwrap().placements().len(), 4);
    }
}
