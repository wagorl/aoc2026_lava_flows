use std::collections::{BTreeSet, HashMap, HashSet};
use std::convert::TryFrom;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Coord {
    x: i64,
    y: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Definition {
    Absolute(Coord),
    Offset { base: String, dx: i64, dy: i64 },
    Midpoint { a: String, b: String },
}

#[derive(Debug)]
struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl UnionFind {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            rank: vec![0; len],
        }
    }

    fn find(&mut self, x: usize) -> usize {
        if self.parent[x] != x {
            let root = self.find(self.parent[x]);
            self.parent[x] = root;
        }
        self.parent[x]
    }

    /// Returns true if this call merged two previously separate sets.
    fn union(&mut self, a: usize, b: usize) -> bool {
        let mut ra = self.find(a);
        let mut rb = self.find(b);

        if ra == rb {
            return false;
        }

        if self.rank[ra] < self.rank[rb] {
            std::mem::swap(&mut ra, &mut rb);
        }

        self.parent[rb] = ra;

        if self.rank[ra] == self.rank[rb] {
            self.rank[ra] += 1;
        }

        true
    }
}

#[derive(Debug)]
struct Aliases {
    index: HashMap<String, usize>,
    uf: UnionFind,
}

impl Aliases {
    /// Returns the union-find representative for an ID.
    fn root_of(&mut self, id: &str) -> Option<usize> {
        let index = *self.index.get(id)?;
        Some(self.uf.find(index))
    }
}

struct DefinitionStore {
    reader: BufReader<File>,
    offsets: HashMap<String, Vec<u64>>,
    loaded: HashMap<String, Vec<Definition>>,
}

impl DefinitionStore {
    fn load_definitions(&mut self, id: &str) -> Result<Vec<Definition>, String> {
        if let Some(definition) = self.loaded.get(id) {
            return Ok(definition.clone());
        }

        // Clone the offsets so the immutable borrow of `self.offsets`
        // ends before we mutably use `self.reader`.
        let offsets = self
            .offsets
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown coordinate: {id}"))?;

        let mut definitions = Vec::with_capacity(offsets.len());

        for offset in offsets {
            self.reader
                .seek(SeekFrom::Start(offset))
                .map_err(|e| e.to_string())?;

            let mut line = String::new();
            let bytes_read = self
                .reader
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;

            if bytes_read == 0 {
                return Err(format!("unexpected end of file while loading {id}"));
            }

            definitions.push(parse_definition(&line)?);
        }

        self.loaded
            .insert(id.to_owned(), definitions.clone());

        Ok(definitions)
    }
}

fn parse_id(line: &str) -> Result<String, String> {
    line.split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| "empty line".into())
}

fn build_index(
    mut reader: BufReader<File>,
) -> io::Result<(BufReader<File>, HashMap<String, Vec<u64>>)> {
    let mut offsets: HashMap<String, Vec<u64>> = HashMap::new();

    loop {
        let offset = reader.stream_position()?;
        let mut line = String::new();

        if reader.read_line(&mut line)? == 0 {
            break;
        }

        let id = parse_id(&line)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        offsets.entry(id).or_default().push(offset);
    }

    Ok((reader, offsets))
}

fn parse_signed_i64(token: &str) -> Result<i64, String> {
    // Explicitly allow a leading `+`, as in `+60`.
    let number = token.strip_prefix('+').unwrap_or(token);
    number
        .parse::<i64>()
        .map_err(|_| format!("invalid coordinate value: {token}"))
}

fn parse_pair(token: &str) -> Result<(i64, i64), String> {
    let (x, y) = token
        .split_once(',')
        .ok_or_else(|| format!("expected x,y coordinate pair, got: {token}"))?;

    Ok((parse_signed_i64(x)?, parse_signed_i64(y)?))
}

fn parse_definition(line: &str) -> Result<Definition, String> {
    let mut parts = line.split_whitespace();

    // The ID is the first token; the caller uses it as the map key.
    parts
        .next()
        .ok_or_else(|| "empty line".to_owned())?;

    if parts.next() != Some("is") {
        return Err("expected 'is' after coordinate ID".into());
    }

    let form = parts
        .next()
        .ok_or_else(|| "missing coordinate definition".to_owned())?;

    let definition = match form {
        "at" => {
            let pair = parts
                .next()
                .ok_or_else(|| "missing absolute coordinate pair".to_owned())?;
            let (x, y) = parse_pair(pair)?;
            Definition::Absolute(Coord { x, y })
        }

        "between" => {
            let a = parts
                .next()
                .ok_or_else(|| "missing first midpoint reference".to_owned())?
                .to_owned();

            if parts.next() != Some("and") {
                return Err("expected 'and' between midpoint references".into());
            }

            let b = parts
                .next()
                .ok_or_else(|| "missing second midpoint reference".to_owned())?
                .to_owned();

            Definition::Midpoint { a, b }
        }

        pair => {
            let (dx, dy) = parse_pair(pair)?;

            if parts.next() != Some("from") {
                return Err("expected 'from' after relative coordinate pair".into());
            }

            let base = parts
                .next()
                .ok_or_else(|| "missing relative-coordinate reference".to_owned())?
                .to_owned();

            Definition::Offset { base, dx, dy }
        }
    };

    if parts.next().is_some() {
        return Err("unexpected extra tokens after definition".into());
    }

    Ok(definition)
}

fn coord_of(
    id: &str,
    aliases: &mut Aliases,
    coords: &HashMap<usize, Coord>,
) -> Result<Option<Coord>, String> {
    let root = aliases
        .root_of(id)
        .ok_or_else(|| format!("unknown ID in alias table: {id}"))?;

    Ok(coords.get(&root).cloned())
}

fn assign(
    id: &str,
    coord: Coord,
    aliases: &mut Aliases,
    coords: &mut HashMap<usize, Coord>,
) -> Result<bool, String> {
    let root = aliases
        .root_of(id)
        .ok_or_else(|| format!("unknown ID in alias table: {id}"))?;

    if let Some(existing) = coords.get(&root) {
        if existing.x != coord.x || existing.y != coord.y {
            return Err(format!(
                "coordinate conflict for {id}: existing ({}, {}), new ({}, {})",
                existing.x, existing.y, coord.x, coord.y
            ));
        }
        return Ok(false);
    }

    coords.insert(root, coord);
    Ok(true)
}

fn checked_coord(x: i128, y: i128) -> Result<Coord, String> {
    let x = i64::try_from(x).map_err(|_| "x coordinate overflow".to_string())?;
    let y = i64::try_from(y).map_err(|_| "y coordinate overflow".to_string())?;
    Ok(Coord { x, y })
}

fn add_offset(base: &Coord, dx: i64, dy: i64) -> Result<Coord, String> {
    checked_coord(
        i128::from(base.x) + i128::from(dx),
        i128::from(base.y) + i128::from(dy),
    )
}

fn subtract_offset(target: &Coord, dx: i64, dy: i64) -> Result<Coord, String> {
    checked_coord(
        i128::from(target.x) - i128::from(dx),
        i128::from(target.y) - i128::from(dy),
    )
}

/// Returns the exact integer midpoint, or an error if either coordinate
/// would be fractional.
fn exact_midpoint(a: &Coord, b: &Coord) -> Result<Coord, String> {
    let x_sum = i128::from(a.x) + i128::from(b.x);
    let y_sum = i128::from(a.y) + i128::from(b.y);

    if x_sum % 2 != 0 || y_sum % 2 != 0 {
        return Err(format!(
            "non-integer midpoint between ({}, {}) and ({}, {})",
            a.x, a.y, b.x, b.y
        ));
    }

    checked_coord(x_sum / 2, y_sum / 2)
}

/// Given the midpoint and one endpoint, calculate the other endpoint.
fn other_endpoint(mid: &Coord, known: &Coord) -> Result<Coord, String> {
    checked_coord(
        2 * i128::from(mid.x) - i128::from(known.x),
        2 * i128::from(mid.y) - i128::from(known.y),
    )
}

fn propagate_all(
    definitions: &[(String, Definition)],
    aliases: &mut Aliases,
    coords: &mut HashMap<usize, Coord>,
) -> Result<(), String> {
    let mut midpoint_conflicts = BTreeSet::new();
    loop {
        let mut changed = false;

        for (target, definition) in definitions {
            match definition {
                Definition::Absolute(coord) => {
                    changed |= assign(target, coord.clone(), aliases, coords)?;
                }

                Definition::Offset { base, dx, dy } => {
                    // Forward: target = base + displacement.
                    if let Some(base_coord) = coord_of(base, aliases, coords)? {
                        let target_coord = add_offset(&base_coord, *dx, *dy)?;
                        changed |= assign(target, target_coord, aliases, coords)?;
                    }

                    // Reverse: base = target - displacement.
                    if let Some(target_coord) = coord_of(target, aliases, coords)? {
                        let base_coord = subtract_offset(&target_coord, *dx, *dy)?;
                        changed |= assign(base, base_coord, aliases, coords)?;
                    }
                }

                Definition::Midpoint { a, b } => {
                    // Forward: target is exactly halfway between a and b.
                    let a_coord = coord_of(a, aliases, coords)?;
                    let b_coord = coord_of(b, aliases, coords)?;

                    if let (Some(a_coord), Some(b_coord)) = (a_coord, b_coord) {
                        match exact_midpoint(&a_coord, &b_coord) {
                            Ok(target_coord) => {
                                changed |= assign(target, target_coord, aliases, coords)?;
                            }
                            Err(reason) => {
                                midpoint_conflicts.insert(format!(
                                    "{reason}; target={target}, endpoints=({a}, {b})"
                                ));
                            }
                        }
                    }

                    // Reverse: with the midpoint and a known, infer b.
                    let target_coord = coord_of(target, aliases, coords)?;
                    let a_coord = coord_of(a, aliases, coords)?;

                    if let (Some(target_coord), Some(a_coord)) =
                        (target_coord, a_coord)
                    {
                        let b_coord = other_endpoint(&target_coord, &a_coord)?;
                        changed |= assign(b, b_coord, aliases, coords)?;
                    }

                    // Reverse: with the midpoint and b known, infer a.
                    let target_coord = coord_of(target, aliases, coords)?;
                    let b_coord = coord_of(b, aliases, coords)?;

                    if let (Some(target_coord), Some(b_coord)) =
                        (target_coord, b_coord)
                    {
                        let a_coord = other_endpoint(&target_coord, &b_coord)?;
                        changed |= assign(a, a_coord, aliases, coords)?;
                    }
                }
            }
        }

        if !changed {
            break;
        }
    }

    if midpoint_conflicts.is_empty() {
        Ok(())
    } else {
        let details = midpoint_conflicts
            .iter()
            .map(|conflict| format!("- {conflict}"))
            .collect::<Vec<_>>()
            .join("\n");

        Err(format!(
            "{} non-integer midpoint contradiction(s):\n{}",
            midpoint_conflicts.len(),
            details
        ))
    }
}

fn infer_aliases(definitions: &[(String, Definition)]) -> Aliases {
    // Include referenced IDs too, even if they have no definition of their own.
    let mut all_ids = Vec::new();

    for (target, definition) in definitions {
        all_ids.push(target.clone());

        match definition {
            Definition::Absolute(_) => {}
            Definition::Offset { base, .. } => all_ids.push(base.clone()),
            Definition::Midpoint { a, b } => {
                all_ids.push(a.clone());
                all_ids.push(b.clone());
            }
        }
    }

    all_ids.sort_unstable();
    all_ids.dedup();

    let index: HashMap<String, usize> = all_ids
        .into_iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();

    let get = |id: &str| -> usize {
        *index
            .get(id)
            .expect("all referenced IDs were collected above")
    };

    let mut uf = UnionFind::new(index.len());

    // Repeat because one union can make two bases or endpoints equivalent,
    // allowing another pair of definitions to match on the next pass.
    loop {
        let mut changed = false;

        // Identical absolute coordinates imply identical points.
        let mut absolutes: HashMap<(i64, i64), usize> = HashMap::new();

        for (target, definition) in definitions {
            if let Definition::Absolute(coord) = definition {
                let target = uf.find(get(target));
                let key = (coord.x, coord.y);

                if let Some(&other) = absolutes.get(&key) {
                    changed |= uf.union(target, other);
                } else {
                    absolutes.insert(key, target);
                }
            }
        }

        // Same base and displacement => same target.
        // Same target and displacement => same base.
        let mut targets_by_base: HashMap<(usize, i64, i64), usize> = HashMap::new();
        let mut bases_by_target: HashMap<(usize, i64, i64), usize> = HashMap::new();

        for (target, definition) in definitions {
            if let Definition::Offset { base, dx, dy } = definition {
                let target = uf.find(get(target));
                let base = uf.find(get(base));

                let base_key = (base, *dx, *dy);
                if let Some(&other_target) = targets_by_base.get(&base_key) {
                    changed |= uf.union(target, other_target);
                } else {
                    targets_by_base.insert(base_key, target);
                }

                let target_key = (target, *dx, *dy);
                if let Some(&other_base) = bases_by_target.get(&target_key) {
                    changed |= uf.union(base, other_base);
                } else {
                    bases_by_target.insert(target_key, base);
                }
            }
        }

        // Same unordered endpoint pair implies the same midpoint.
        let mut midpoints: HashMap<(usize, usize), usize> = HashMap::new();

        for (target, definition) in definitions {
            if let Definition::Midpoint { a, b } = definition {
                let target = uf.find(get(target));
                let mut a = uf.find(get(a));
                let mut b = uf.find(get(b));

                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }

                if let Some(&other_target) = midpoints.get(&(a, b)) {
                    changed |= uf.union(target, other_target);
                } else {
                    midpoints.insert((a, b), target);
                }
            }
        }

        // If the same target is the midpoint of (a, b) and (a, c),
        // then b and c must be the same point. Check all shared-endpoint cases.
        let midpoint_defs: Vec<(usize, usize, usize)> = definitions
            .iter()
            .filter_map(|(target, definition)| {
                if let Definition::Midpoint { a, b } = definition {
                    Some((
                        uf.find(get(target)),
                        uf.find(get(a)),
                        uf.find(get(b)),
                    ))
                } else {
                    None
                }
            })
            .collect();

        for i in 0..midpoint_defs.len() {
            for j in (i + 1)..midpoint_defs.len() {
                let (t1, a, b) = midpoint_defs[i];
                let (t2, c, d) = midpoint_defs[j];

                if t1 != t2 {
                    continue;
                }

                if a == c {
                    changed |= uf.union(b, d);
                }
                if a == d {
                    changed |= uf.union(b, c);
                }
                if b == c {
                    changed |= uf.union(a, d);
                }
                if b == d {
                    changed |= uf.union(a, c);
                }
            }
        }

        if !changed {
            break;
        }
    }

    Aliases { index, uf }
}

fn load_all_definitions(
    store: &mut DefinitionStore,
) -> Result<Vec<(String, Definition)>, String> {
    let ids: Vec<String> = store.offsets.keys().cloned().collect();
    let mut definitions = Vec::new();

    for id in ids {
        for definition in store.load_definitions(&id)? {
            definitions.push((id.clone(), definition));
        }
    }

    Ok(definitions)
}


fn resolve_all(
    definitions: &[(String, Definition)],
    aliases: &mut Aliases,
) -> Result<HashMap<usize, Coord>, String> {
    let mut coordinates = HashMap::new();

    for (id, definition) in definitions {
        if let Definition::Absolute(coord) = definition {
            assign(id, *coord, aliases, &mut coordinates)?;
        }
    }

    if let Err(report) = propagate_all(definitions, aliases, &mut coordinates) {
        eprintln!("{report}");
    }

    Ok(coordinates)
}

fn required_coord(
    id: &str,
    aliases: &mut Aliases,
    coordinates: &HashMap<usize, Coord>,
) -> Result<Coord, String> {
    let root = aliases
        .root_of(id)
        .ok_or_else(|| format!("{id} is missing from the alias table"))?;

    coordinates
        .get(&root)
        .copied()
        .ok_or_else(|| format!("{id} remains unresolved"))
}

fn main() -> Result<(), String> {
    let file = File::open("input")
        .map_err(|e| format!("could not open input: {e}"))?;

    let (reader, offsets) = build_index(BufReader::new(file))
        .map_err(|e| e.to_string())?;

    let mut store = DefinitionStore {
        reader,
        offsets,
        loaded: HashMap::new(),
    };

    let definitions = load_all_definitions(&mut store)?;
    let mut aliases = infer_aliases(&definitions);
    let coordinates = resolve_all(&definitions, &mut aliases)?;

    let shovel = required_coord("SHOVEL", &mut aliases, &coordinates)?;
    println!("SHOVEL at ({},{})", shovel.x, shovel.y);

/*    let x = required_coord("X", &mut aliases, &coordinates)?;
    println!("X at ({},{})", x.x, x.y);*/

    let mut ids_by_coord: HashMap<Coord, Vec<String>> = HashMap::new();

    // Split the borrows: look up IDs immutably while path-compressing the
    // union-find mutably.
    let (index, uf) = (&aliases.index, &mut aliases.uf);

    for (id, &id_index) in index {
        let root = uf.find(id_index);

        if let Some(&coord) = coordinates.get(&root) {
            ids_by_coord.entry(coord).or_default().push(id.clone());
        }
    }

    let resolved_ids: usize = ids_by_coord.values().map(Vec::len).sum();
    let resolved_points: HashSet<Coord> = ids_by_coord.keys().copied().collect();
    let distinct_x: HashSet<i64> = resolved_points.iter().map(|point| point.x).collect();

    println!("resolved IDs: {resolved_ids}");
    println!("unique positions: {}", resolved_points.len());
    println!("distinct x-values: {}", distinct_x.len());

    let mut points: Vec<_> = ids_by_coord.into_iter().collect();
    points.sort_by_key(|(point, _)| (point.x, point.y));

    for (point, mut ids) in points {
        ids.sort_unstable();
        println!("ID(s) [{}] at ({},{})", ids.join(", "), point.x, point.y);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_file_path() -> PathBuf {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!(
            "coordinate_tests_{}_{}.txt",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn parse_functions_accept_valid_inputs() {
        assert_eq!(parse_id("alpha is at 1,2").unwrap(), "alpha");
        assert_eq!(parse_signed_i64("+60").unwrap(), 60);
        assert_eq!(parse_signed_i64("-12").unwrap(), -12);
        assert_eq!(parse_pair("+60,-12").unwrap(), (60, -12));

        assert!(parse_id("   ").is_err());
        assert!(parse_signed_i64("nope").is_err());
        assert!(parse_pair("1").is_err());
        assert!(parse_pair("1,nope").is_err());
    }

    #[test]
    fn parse_definition_parses_each_form() {
        assert_eq!(
            parse_definition("A is at 10,-20").unwrap(),
            Definition::Absolute(Coord { x: 10, y: -20 })
        );
        assert_eq!(
            parse_definition("B is +3,-4 from A").unwrap(),
            Definition::Offset {
                base: "A".to_owned(),
                dx: 3,
                dy: -4,
            }
        );
        assert_eq!(
            parse_definition("C is between A and B").unwrap(),
            Definition::Midpoint {
                a: "A".to_owned(),
                b: "B".to_owned(),
            }
        );
    }

    #[test]
    fn parse_definition_rejects_malformed_inputs() {
        for line in [
            "",
            "A at 1,2",
            "A is",
            "A is at",
            "A is at 1",
            "A is 1,2 A",
            "A is 1,2 from",
            "A is between A B",
            "A is between A and",
            "A is at 1,2 extra",
        ] {
            assert!(parse_definition(line).is_err(), "accepted: {line:?}");
        }
    }

    #[test]
    fn union_find_merges_sets_and_alias_lookup_handles_unknown_ids() {
        let mut uf = UnionFind::new(4);

        assert!(uf.union(0, 1));
        assert!(!uf.union(0, 1));
        assert!(uf.union(2, 3));
        assert!(uf.union(1, 2));

        let root = uf.find(0);
        for index in 0..4 {
            assert_eq!(uf.find(index), root);
        }

        let mut aliases = Aliases {
            index: HashMap::from([
                ("A".to_owned(), 0),
                ("B".to_owned(), 1),
                ("C".to_owned(), 2),
            ]),
            uf: UnionFind::new(3),
        };
        aliases.uf.union(0, 1);

        assert_eq!(aliases.root_of("A"), aliases.root_of("B"));
        assert_eq!(aliases.root_of("missing"), None);
    }

    #[test]
    fn coord_of_returns_coordinates_for_aliases() {
        let mut aliases = Aliases {
            index: HashMap::from([
                ("A".to_owned(), 0),
                ("B".to_owned(), 1),
            ]),
            uf: UnionFind::new(2),
        };
        aliases.uf.union(0, 1);

        let root = aliases.root_of("A").unwrap();
        let coords = HashMap::from([(root, Coord { x: 7, y: -9 })]);

        assert_eq!(
            coord_of("B", &mut aliases, &coords).unwrap(),
            Some(Coord { x: 7, y: -9 })
        );
        assert!(coord_of("unknown", &mut aliases, &coords).is_err());
    }

    #[test]
    fn build_index_definition_store_loads_definitions_by_id() {
        let path = temp_file_path();
        fs::write(
            &path,
            "A is at 1,2\nB is +3,-4 from A\nA is between B and B\n",
        )
        .unwrap();

        let file = File::open(&path).unwrap();
        let (reader, offsets) = build_index(BufReader::new(file)).unwrap();
        assert_eq!(offsets["A"].len(), 2);
        assert_eq!(offsets["B"].len(), 1);

        let mut store = DefinitionStore {
            reader,
            offsets,
            loaded: HashMap::new(),
        };

        assert_eq!(
            store.load_definitions("A").unwrap(),
            vec![
                Definition::Absolute(Coord { x: 1, y: 2 }),
                Definition::Midpoint {
                    a: "B".to_owned(),
                    b: "B".to_owned(),
                },
            ]
        );
        assert_eq!(
            store.load_definitions("B").unwrap(),
            vec![Definition::Offset {
                base: "A".to_owned(),
                dx: 3,
                dy: -4,
            }]
        );

        // A second load uses the cached definitions.
        assert_eq!(store.load_definitions("A").unwrap().len(), 2);
        assert!(store.load_definitions("missing").is_err());

        drop(store);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn build_index_rejects_blank_lines() {
        let path = temp_file_path();
        fs::write(&path, "A is at 1,2\n\n").unwrap();

        let file = File::open(&path).unwrap();
        assert!(build_index(BufReader::new(file)).is_err());

        fs::remove_file(path).unwrap();
    }

    fn aliases_for(ids: &[&str]) -> Aliases {
        let index = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.to_string(), i))
            .collect();

        Aliases {
            index,
            uf: UnionFind::new(ids.len()),
        }
    }

    #[test]
    fn assign_inserts_coordinate_for_alias_root() {
        let mut aliases = aliases_for(&["A", "B"]);
        aliases.uf.union(0, 1);
        let mut coords = HashMap::new();

        assert_eq!(
            assign("B", Coord { x: 3, y: -4 }, &mut aliases, &mut coords),
            Ok(true)
        );

        let root = aliases.root_of("A").unwrap();
        assert_eq!(coords.get(&root), Some(&Coord { x: 3, y: -4 }));
    }

    #[test]
    fn assign_returns_false_for_matching_existing_coordinate() {
        let mut aliases = aliases_for(&["A"]);
        let root = aliases.root_of("A").unwrap();
        let mut coords = HashMap::from([(root, Coord { x: 3, y: -4 })]);

        assert_eq!(
            assign("A", Coord { x: 3, y: -4 }, &mut aliases, &mut coords),
            Ok(false)
        );
        assert_eq!(coords.len(), 1);
    }

    #[test]
    fn assign_rejects_conflicting_coordinate() {
        let mut aliases = aliases_for(&["A"]);
        let root = aliases.root_of("A").unwrap();
        let mut coords = HashMap::from([(root, Coord { x: 3, y: -4 })]);

        let error = assign("A", Coord { x: 5, y: -4 }, &mut aliases, &mut coords)
            .unwrap_err();

        assert_eq!(
            error,
            "coordinate conflict for A: existing (3, -4), new (5, -4)"
        );
        assert_eq!(coords.get(&root), Some(&Coord { x: 3, y: -4 }));
    }

    #[test]
    fn assign_rejects_unknown_id() {
        let mut aliases = aliases_for(&["A"]);
        let mut coords = HashMap::new();

        assert_eq!(
            assign("missing", Coord { x: 1, y: 2 }, &mut aliases, &mut coords),
            Err("unknown ID in alias table: missing".to_string())
        );
    }

    #[test]
    fn checked_coord_accepts_i64_boundaries() {
        assert_eq!(
            checked_coord(i128::from(i64::MIN), i128::from(i64::MAX)),
            Ok(Coord { x: i64::MIN, y: i64::MAX })
        );
    }

    #[test]
    fn checked_coord_rejects_x_and_y_overflow() {
        assert_eq!(
            checked_coord(i128::from(i64::MAX) + 1, 0),
            Err("x coordinate overflow".to_string())
        );
        assert_eq!(
            checked_coord(0, i128::from(i64::MIN) - 1),
            Err("y coordinate overflow".to_string())
        );
    }

    #[test]
    fn add_offset_adds_each_component() {
        let base = Coord { x: 10, y: -20 };

        assert_eq!(
            add_offset(&base, -3, 7),
            Ok(Coord { x: 7, y: -13 })
        );
    }

    #[test]
    fn add_offset_rejects_coordinate_overflow() {
        assert_eq!(
            add_offset(&Coord { x: i64::MAX, y: 0 }, 1, 0),
            Err("x coordinate overflow".to_string())
        );
        assert_eq!(
            add_offset(&Coord { x: 0, y: i64::MIN }, 0, -1),
            Err("y coordinate overflow".to_string())
        );
    }

    #[test]
    fn subtract_offset_subtracts_each_component() {
        let target = Coord { x: 10, y: -20 };

        assert_eq!(
            subtract_offset(&target, -3, 7),
            Ok(Coord { x: 13, y: -27 })
        );
    }

    #[test]
    fn subtract_offset_rejects_coordinate_overflow() {
        assert_eq!(
            subtract_offset(&Coord { x: i64::MIN, y: 0 }, 1, 0),
            Err("x coordinate overflow".to_string())
        );
        assert_eq!(
            subtract_offset(&Coord { x: 0, y: i64::MAX }, 0, -1),
            Err("y coordinate overflow".to_string())
        );
    }

    #[test]
    fn exact_midpoint_returns_integer_midpoint() {
        assert_eq!(
            exact_midpoint(
                &Coord { x: -4, y: 2 },
                &Coord { x: 2, y: 8 }
            ),
            Ok(Coord { x: -1, y: 5 })
        );
    }

    #[test]
    fn exact_midpoint_rejects_fractional_component() {
        let error = exact_midpoint(
            &Coord { x: 0, y: 2 },
            &Coord { x: 1, y: 4 },
        )
        .unwrap_err();

        assert_eq!(
            error,
            "non-integer midpoint between (0, 2) and (1, 4)"
        );
    }

    #[test]
    fn other_endpoint_calculates_endpoint_from_midpoint() {
        assert_eq!(
            other_endpoint(
                &Coord { x: 5, y: -3 },
                &Coord { x: 2, y: 4 }
            ),
            Ok(Coord { x: 8, y: -10 })
        );
    }

    #[test]
    fn other_endpoint_rejects_coordinate_overflow() {
        assert_eq!(
            other_endpoint(
                &Coord { x: i64::MAX, y: 0 },
                &Coord { x: i64::MIN, y: 0 }
            ),
            Err("x coordinate overflow".to_string())
        );
    }

    fn definitions(items: Vec<(&str, Definition)>) -> Vec<(String, Definition)> {
        items
            .into_iter()
            .map(|(id, definition)| (id.to_owned(), definition))
            .collect()
    }

    fn run_propagation(
        definitions: &[(String, Definition)],
    ) -> Result<(Aliases, HashMap<usize, Coord>), String> {
        let mut aliases = infer_aliases(definitions);
        let mut coords = HashMap::new();
        propagate_all(definitions, &mut aliases, &mut coords)?;
        Ok((aliases, coords))
    }

    fn assert_same_alias(aliases: &mut Aliases, a: &str, b: &str) {
        assert_eq!(aliases.root_of(a), aliases.root_of(b), "{a} and {b}");
    }

    fn assert_coord(
        aliases: &mut Aliases,
        coords: &HashMap<usize, Coord>,
        id: &str,
        expected: Coord,
    ) {
        assert_eq!(coord_of(id, aliases, coords).unwrap(), Some(expected));
    }

    #[test]
    fn propagate_all_resolves_absolute_and_forward_offset_chain() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 1, y: 2 })),
            (
                "B",
                Definition::Offset {
                    base: "A".to_owned(),
                    dx: 3,
                    dy: -4,
                },
            ),
            (
                "C",
                Definition::Offset {
                    base: "B".to_owned(),
                    dx: -2,
                    dy: 5,
                },
            ),
        ]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_coord(&mut aliases, &coords, "A", Coord { x: 1, y: 2 });
        assert_coord(&mut aliases, &coords, "B", Coord { x: 4, y: -2 });
        assert_coord(&mut aliases, &coords, "C", Coord { x: 2, y: 3 });
    }

    #[test]
    fn propagate_all_infers_base_from_absolute_target() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 2, y: 10 })),
            (
                "B",
                Definition::Offset {
                    base: "A".to_owned(),
                    dx: 5,
                    dy: -3,
                },
            ),
        ]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_coord(&mut aliases, &coords, "B", Coord { x: 7, y: 7 });
        // B is also defined as A + (5, -3), so A = B - (5, -3).
        assert_coord(&mut aliases, &coords, "A", Coord { x: 2, y: 10 });
    }

    #[test]
    fn propagate_all_resolves_midpoint_from_endpoints() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: -4, y: 2 })),
            ("B", Definition::Absolute(Coord { x: 2, y: 8 })),
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
        ]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_coord(&mut aliases, &coords, "M", Coord { x: -1, y: 5 });
    }

    #[test]
    fn propagate_all_infers_missing_midpoint_endpoint() {
        let defs = definitions(vec![
            ("M", Definition::Absolute(Coord { x: 5, y: 5 })),
            ("A", Definition::Absolute(Coord { x: 2, y: 3 })),
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
        ]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_coord(&mut aliases, &coords, "B", Coord { x: 8, y: 7 });
    }

    #[test]
    fn propagate_all_infers_missing_first_midpoint_endpoint() {
        let defs = definitions(vec![
            ("M", Definition::Absolute(Coord { x: 5, y: 5 })),
            ("B", Definition::Absolute(Coord { x: 8, y: 7 })),
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
        ]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_coord(&mut aliases, &coords, "A", Coord { x: 2, y: 3 });
    }

    #[test]
    fn propagate_all_leaves_unresolved_references_unassigned() {
        let defs = definitions(vec![(
            "B",
            Definition::Offset {
                base: "A".to_owned(),
                dx: 1,
                dy: 2,
            },
        )]);

        let (mut aliases, coords) = run_propagation(&defs).unwrap();

        assert_eq!(coord_of("A", &mut aliases, &coords).unwrap(), None);
        assert_eq!(coord_of("B", &mut aliases, &coords).unwrap(), None);
    }

    #[test]
    fn propagate_all_rejects_conflicting_absolute_definitions() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 1, y: 2 })),
            ("A", Definition::Absolute(Coord { x: 3, y: 4 })),
        ]);

        let error = run_propagation(&defs).unwrap_err();
        assert!(error.contains("coordinate conflict for A"));
    }

    #[test]
    fn propagate_all_reports_non_integer_midpoint_contradiction() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 0, y: 2 })),
            ("B", Definition::Absolute(Coord { x: 1, y: 4 })),
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
        ]);

        let error = run_propagation(&defs).unwrap_err();

        assert!(error.contains("1 non-integer midpoint contradiction(s)"));
        assert!(error.contains("target=M, endpoints=(A, B)"));
    }

    #[test]
    fn propagate_all_reports_offset_overflow() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: i64::MAX, y: 0 })),
            (
                "B",
                Definition::Offset {
                    base: "A".to_owned(),
                    dx: 1,
                    dy: 0,
                },
            ),
        ]);

        assert_eq!(
            run_propagation(&defs).unwrap_err(),
            "x coordinate overflow"
        );
    }

    #[test]
    fn infer_aliases_unions_targets_with_identical_absolute_coordinates() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 3, y: -2 })),
            ("B", Definition::Absolute(Coord { x: 3, y: -2 })),
        ]);

        let mut aliases = infer_aliases(&defs);
        assert_same_alias(&mut aliases, "A", "B");
    }

    #[test]
    fn infer_aliases_unions_targets_with_same_base_and_offset() {
        let defs = definitions(vec![
            (
                "A",
                Definition::Offset {
                    base: "base".to_owned(),
                    dx: 4,
                    dy: -1,
                },
            ),
            (
                "B",
                Definition::Offset {
                    base: "base".to_owned(),
                    dx: 4,
                    dy: -1,
                },
            ),
        ]);

        let mut aliases = infer_aliases(&defs);
        assert_same_alias(&mut aliases, "A", "B");
    }

    #[test]
    fn infer_aliases_unions_bases_with_same_target_and_offset() {
        let defs = definitions(vec![
            (
                "target",
                Definition::Offset {
                    base: "A".to_owned(),
                    dx: 4,
                    dy: -1,
                },
            ),
            (
                "target",
                Definition::Offset {
                    base: "B".to_owned(),
                    dx: 4,
                    dy: -1,
                },
            ),
        ]);

        let mut aliases = infer_aliases(&defs);
        assert_same_alias(&mut aliases, "A", "B");
    }

    #[test]
    fn infer_aliases_unions_targets_with_same_unordered_midpoint_endpoints() {
        let defs = definitions(vec![
            (
                "M1",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
            (
                "M2",
                Definition::Midpoint {
                    a: "B".to_owned(),
                    b: "A".to_owned(),
                },
            ),
        ]);

        let mut aliases = infer_aliases(&defs);
        assert_same_alias(&mut aliases, "M1", "M2");
    }

    #[test]
    fn infer_aliases_unions_other_endpoints_for_shared_midpoint() {
        let defs = definitions(vec![
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "B".to_owned(),
                },
            ),
            (
                "M",
                Definition::Midpoint {
                    a: "A".to_owned(),
                    b: "C".to_owned(),
                },
            ),
        ]);

        let mut aliases = infer_aliases(&defs);
        assert_same_alias(&mut aliases, "B", "C");
    }

    #[test]
    fn infer_aliases_includes_referenced_ids_without_definitions() {
        let defs = definitions(vec![(
            "M",
            Definition::Midpoint {
                a: "A".to_owned(),
                b: "B".to_owned(),
            },
        )]);

        let mut aliases = infer_aliases(&defs);

        assert!(aliases.root_of("M").is_some());
        assert!(aliases.root_of("A").is_some());
        assert!(aliases.root_of("B").is_some());
        assert_eq!(aliases.index.len(), 3);
    }

    fn store_from_text(contents: &str) -> (DefinitionStore, PathBuf) {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

        let path = std::env::temp_dir().join(format!(
            "resolution_function_tests_{}_{}.txt",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));

        fs::write(&path, contents).unwrap();

        let file = File::open(&path).unwrap();
        let (reader, offsets) = build_index(BufReader::new(file)).unwrap();

        (
            DefinitionStore {
                reader,
                offsets,
                loaded: HashMap::new(),
            },
            path,
        )
    }

    #[test]
    fn load_all_definitions_loads_all_ids_and_repeated_definitions() {
        let (mut store, path) = store_from_text(
            "A is at 1,2\n\
             B is 3,4 from A\n\
             A is between B and B\n",
        );

        let loaded = load_all_definitions(&mut store).unwrap();

        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.iter().filter(|(id, _)| id == "A").count(), 2);
        assert_eq!(loaded.iter().filter(|(id, _)| id == "B").count(), 1);

        assert!(loaded.iter().any(|(id, definition)| {
            id == "A" && definition == &Definition::Absolute(Coord { x: 1, y: 2 })
        }));
        assert!(loaded.iter().any(|(id, definition)| {
            id == "A"
                && definition
                    == &Definition::Midpoint {
                        a: "B".to_owned(),
                        b: "B".to_owned(),
                    }
        }));
        assert!(loaded.iter().any(|(id, definition)| {
            id == "B"
                && definition
                    == &Definition::Offset {
                        base: "A".to_owned(),
                        dx: 3,
                        dy: 4,
                    }
        }));

        drop(store);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn load_all_definitions_returns_parse_errors() {
        let (mut store, path) = store_from_text("A is invalid\n");

        assert!(load_all_definitions(&mut store).is_err());

        drop(store);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn resolve_all_propagates_absolute_and_offset_definitions() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 1, y: 2 })),
            (
                "B",
                Definition::Offset {
                    base: "A".to_owned(),
                    dx: 3,
                    dy: 4,
                },
            ),
        ]);
        let mut aliases = infer_aliases(&defs);

        let coordinates = resolve_all(&defs, &mut aliases).unwrap();

        assert_eq!(
            required_coord("A", &mut aliases, &coordinates),
            Ok(Coord { x: 1, y: 2 })
        );
        assert_eq!(
            required_coord("B", &mut aliases, &coordinates),
            Ok(Coord { x: 4, y: 6 })
        );
    }

    #[test]
    fn resolve_all_returns_error_for_conflicting_absolute_definitions() {
        let defs = definitions(vec![
            ("A", Definition::Absolute(Coord { x: 1, y: 2 })),
            ("A", Definition::Absolute(Coord { x: 3, y: 4 })),
        ]);
        let mut aliases = infer_aliases(&defs);

        let error = resolve_all(&defs, &mut aliases).unwrap_err();

        assert!(error.contains("coordinate conflict for A"));
    }

    #[test]
    fn required_coord_returns_coordinate_for_known_id() {
        let defs = definitions(vec![(
            "A",
            Definition::Absolute(Coord { x: 7, y: -2 }),
        )]);
        let mut aliases = infer_aliases(&defs);
        let coordinates = resolve_all(&defs, &mut aliases).unwrap();

        assert_eq!(
            required_coord("A", &mut aliases, &coordinates),
            Ok(Coord { x: 7, y: -2 })
        );
    }

    #[test]
    fn required_coord_errors_for_unknown_id() {
        let defs = definitions(vec![(
            "A",
            Definition::Absolute(Coord { x: 1, y: 2 }),
        )]);
        let mut aliases = infer_aliases(&defs);
        let coordinates = resolve_all(&defs, &mut aliases).unwrap();

        assert_eq!(
            required_coord("missing", &mut aliases, &coordinates),
            Err("missing is missing from the alias table".to_owned())
        );
    }

    #[test]
    fn required_coord_errors_for_unresolved_id() {
        let defs = definitions(vec![(
            "B",
            Definition::Offset {
                base: "A".to_owned(),
                dx: 1,
                dy: 2,
            },
        )]);
        let mut aliases = infer_aliases(&defs);
        let coordinates = resolve_all(&defs, &mut aliases).unwrap();

        assert_eq!(
            required_coord("A", &mut aliases, &coordinates),
            Err("A remains unresolved".to_owned())
        );
    }
}