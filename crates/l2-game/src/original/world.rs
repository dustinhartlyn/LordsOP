//! Fictional provinces and routes for both campaign ladders. Every world
//! is authored as a set of settlement sites, coast parameters and a watershed.
//! Tile metadata and the cartographic preview are made from the same geometry.

use super::data_sheets::{pack_pl8, Grid};
use super::{noise, WATER};
use l2_formats::maps::{MapSet, MapSlot, Plane, LATTICE_LEN, PLANE_COUNT, PLANE_DIM, PLANE_LEN, SLOT_LEN};
use l2_kingdom::map::flags;

const SLOT_COUNT: usize = 54;
const N: i32 = PLANE_DIM as i32;
const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
const ROAD: [u8; 16] = [0, 6, 7, 2, 8, 0, 3, 10, 9, 5, 1, 11, 4, 12, 13, 14];
const STARTS: [u8; 12] = [1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 0, 0];

type Point = (i32, i32);

struct World {
    slot: usize,
    name: &'static str,
    counties: &'static [&'static str],
    // Grid orientation (flip/swap), width, height, and watershed axis offset.
    profile: (u8, i32, i32, i32),
}

const WORLDS: &[World] = &[
    World { slot: 0, name: "The Linden March", counties: &["Hawkridge", "Lindengate", "Willowby", "Barrow Cross", "Westmere", "Alderhold", "Rook's Ford", "Vale End", "Ashfield", "Gilden Tor", "Greyholt", "Wren's Rest"], profile: (0, 28, 28, 2) },
    World { slot: 2, name: "The Reedwater Vale", counties: &["Reed Hall", "Bridgeward", "Sedgewick", "Heron Fen", "Mallen Brook", "Whitebank", "Glasstarn", "Rush End", "Osier", "Fishwick"], profile: (2, 26, 28, -2) },
    World { slot: 3, name: "The Five Fords", counties: &["Oakenford", "Eel Ford", "Sunreach", "Sparrow Ford", "Claybank", "Brae Ford", "Moor Hall", "Tinker Ford", "Holt", "Crown Ash", "Flagstone", "Watch Knoll"], profile: (5, 28, 28, -5) },
    World { slot: 4, name: "The Iron Crown", counties: &["Hammerstead", "Iron Cap", "Redwall", "Anvil", "Hearthspire", "Hawksfell", "Mossgate", "Stagwatch", "Furnace End", "Longtarn", "Blackheath", "Flint Ridge"], profile: (3, 26, 29, 4) },
    World { slot: 5, name: "The Brass Coast", counties: &["Copperstrand", "Bell Quay", "Beacon Fell", "Sable Haven", "Netherport", "Silver Spit", "Windwick", "Abalone", "Cliff's End", "Marsh Bay", "Thornfleet"], profile: (4, 29, 26, 1) },
    World { slot: 7, name: "The High Lanterns", counties: &["Lantern Peak", "Shepherd's Rest", "Cragfoot", "Windglass", "High Hearth", "Cloud Ward", "Tower Glen", "Eagle's Cairn", "Bellrock", "Sleetfell", "Moon Hill", "Harroweth"], profile: (6, 27, 27, -3) },
    World { slot: 12, name: "The Foxglove Weald", counties: &["Foxglove", "Hazelward", "Fern Hill", "Yew Gate", "Otterbank", "Beech End", "Pine Hollow", "Hart's Walk"], profile: (1, 24, 23, 3) },
    World { slot: 17, name: "The Wrenwood", counties: &["Wren Hall", "Oatwick", "Woodbridge", "Briar Mill", "Birchleigh", "Millgate"], profile: (0, 24, 22, 4) },
    World { slot: 41, name: "The Falcon Road", counties: &["Kite Hall", "Haw's Watch", "Talonside", "Vale Road", "Swiftmere", "Larkspur", "Kestrel Tor", "Hillward", "Dry Mile", "Pilgrim's Well", "Far Oak", "Old Post"], profile: (7, 29, 26, 0) },
    World { slot: 42, name: "The Stormward Reach", counties: &["Stormgate", "Rainbarrow", "Whalebone", "Whitecap", "Tempest End", "Wicklow", "Gull Watch", "Hail's Rest", "Greyhaven", "West Reef", "Seabreak", "North Light"], profile: (1, 27, 27, -1) },
    World { slot: 44, name: "The Rowan Basin", counties: &["East Rowan", "Firethorn", "Swanwick", "The Weir", "Duskpool", "Crowbarrow", "Birch Ford", "Drift Bank", "Red Vale", "Cobblewell"], profile: (2, 28, 26, -4) },
    World { slot: 45, name: "The Cinder Fells", counties: &["Coal Ridge", "Cairn Gate", "Gorse Hall", "Carver's Gap", "Sootstead", "Dunwick", "Cinderbank", "Slate House", "Sparkside"], profile: (7, 25, 26, 5) },
    World { slot: 52, name: "The Glasswater", counties: &["Glassmouth", "Mirror Ward", "Iris Bank", "Frostwick", "Eider Hall", "Bluefen"], profile: (5, 27, 23, -2) },
    World { slot: 53, name: "The Ember Downs", counties: &["Emberhall", "Saffron Down", "Low Beacon", "Hayward", "Cricket Hill", "Clay Tor", "Poppy Vale", "Sunbarrow"], profile: (6, 26, 26, 1) },
];

pub(crate) const MAP_NAMES: &[&str] = &{
    let mut names = [""; SLOT_COUNT];
    let mut i = 0;
    while i < WORLDS.len() {
        names[WORLDS[i].slot] = WORLDS[i].name;
        i += 1;
    }
    names
};

pub(crate) const COUNTY_NAMES: &[&[&str]] = &{
    let mut names: [&[&str]; SLOT_COUNT] = [&[]; SLOT_COUNT];
    let mut i = 0;
    while i < WORLDS.len() {
        names[WORLDS[i].slot] = WORLDS[i].counties;
        i += 1;
    }
    names
};

fn idx(x: i32, y: i32) -> usize {
    (y * N + x) as usize
}

fn variant(x: i32, y: i32, seed: usize, count: u8) -> u8 {
    (noise(x, y, seed as u32) % u32::from(count)) as u8
}

fn centres(world: &World) -> Vec<Point> {
    const SMALL: [Point; 9] = [(20, 20), (43, 22), (19, 43), (42, 44), (31, 32),
        (32, 14), (31, 49), (46, 33), (15, 31)];
    let (orient, ..) = world.profile;
    // The 12-place template has four columns in each row, spaced so that
    // the fixed footprints cannot overlap even when reflected.
    const LARGE: [Point; 12] = [(17, 19), (29, 17), (41, 19), (52, 24), (14, 32), (26, 31),
        (38, 32), (49, 36), (17, 44), (29, 46), (41, 44), (51, 47)];
    let template = if world.counties.len() > SMALL.len() { &LARGE[..] } else { &SMALL[..] };
    template[..world.counties.len()].iter().map(|&(mut x, mut y)| {
        if orient & 1 != 0 { x = N - 1 - x; }
        if orient & 2 != 0 { y = N - 1 - y; }
        if orient & 4 != 0 { std::mem::swap(&mut x, &mut y); }
        (x, y)
    }).collect()
}

fn river_x(y: i32, offset: i32) -> i32 {
    let phase = (y + 8).rem_euclid(38);
    28 + offset + (phase.min(38 - phase) * 2 / 5)
}

fn route_road(
    roads: &mut [bool; PLANE_LEN],
    blocked: &[bool; PLANE_LEN],
    real_land: &[bool; PLANE_LEN],
    wet: &[bool; PLANE_LEN],
    rough: &[bool; PLANE_LEN],
    near_farm: &[bool; PLANE_LEN],
    start: Point,
    goal: Point,
) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    let s = idx(start.0, start.1);
    let g = idx(goal.0, goal.1);
    if s == g {
        roads[s] = true;
        return;
    }

    let mut dist = [u32::MAX; PLANE_LEN];
    let mut prev = [u16::MAX; PLANE_LEN];
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
    dist[s] = 0;
    heap.push(Reverse((0, s)));

    while let Some(Reverse((d, cur))) = heap.pop() {
        if d > dist[cur] {
            continue;
        }
        if cur == g {
            break;
        }
        let cx = cur as i32 % N;
        let cy = cur as i32 / N;
        for (dx, dy) in DIRS {
            let nx = cx + dx;
            let ny = cy + dy;
            if !(1..N - 1).contains(&nx) || !(1..N - 1).contains(&ny) {
                continue;
            }
            let ni = idx(nx, ny);
            if ni != g && (blocked[ni] || !real_land[ni]) {
                continue;
            }
            let step = if roads[ni] {
                1
            } else if wet[ni] {
                16
            } else if rough[ni] {
                24
            } else if near_farm[ni] {
                9
            } else {
                5
            };
            let nd = d + step;
            if nd < dist[ni] {
                dist[ni] = nd;
                prev[ni] = cur as u16;
                heap.push(Reverse((nd, ni)));
            }
        }
    }

    // Reconstruct the obstacle-free orthogonal road path
    if prev[g] != u16::MAX {
        let mut cur = g;
        roads[cur] = true;
        while cur != s && prev[cur] != u16::MAX {
            cur = prev[cur] as usize;
            roads[cur] = true;
        }
    }
}

/// Build `3..=6` short regional merchant routes (matching `l2_kingdom::merchant::ROUTES = 6`)
/// with strictly unique first-scanned counties so `pick_merchant_starts` spawns every caravan
/// and every county — including the map center — is visited every few turns along connected roads.
fn assign_merchant_routes(towns: &[Point]) -> Vec<Vec<u8>> {
    let k = towns.len();
    let route_count = ((k + 1) / 2).clamp(3, 6).min(k);
    let mut per_county: Vec<Vec<u8>> = vec![Vec::new(); k];

    // Sort all counties in the exact (y, x) scan order that `load_planes` reads Plane::Marker.
    // The first `route_count` counties become the strictly unique `cells[0]` start head of each route.
    let mut scan_order: Vec<usize> = (0..k).collect();
    scan_order.sort_by_key(|&c| (towns[c].1, towns[c].0));

    let dist2 = |a: Point, b: Point| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
    let mut routes: Vec<Vec<usize>> = Vec::with_capacity(route_count);
    for r in 0..route_count {
        let head = scan_order[r];
        routes.push(vec![head]);
        per_county[head].push((r + 1) as u8);
    }

    // Assign every remaining county to a nearby route whose head appears earlier in scan order,
    // balancing route lengths gently so no county is paired with a distant opposite-corner hub.
    for &c in &scan_order[route_count..] {
        let best_r = (0..route_count)
            .min_by_key(|&r| {
                let d = routes[r]
                    .iter()
                    .map(|&m| dist2(towns[c], towns[m]))
                    .min()
                    .unwrap_or(i32::MAX) as usize;
                let cap_pen = if routes[r].len() >= 3 { 900 } else { routes[r].len() * 140 };
                d + cap_pen
            })
            .unwrap_or(0);
        routes[best_r].push(c);
        per_county[c].push((best_r + 1) as u8);
    }

    // If any route only has 1 county, link it to its nearest county that comes AFTER its head in scan order
    // (or if none comes after, its nearest neighbor whose route already has >=2 counties and whose head is different).
    for r in 0..route_count {
        if routes[r].len() >= 2 {
            continue;
        }
        let head = routes[r][0];
        let head_rank = scan_order.iter().position(|&c| c == head).unwrap();
        let best_partner = scan_order
            .iter()
            .enumerate()
            .filter(|&(rank, &c)| rank > head_rank && !routes[r].contains(&c) && per_county[c].len() < 4)
            .min_by_key(|&(_, &c)| dist2(towns[head], towns[c]))
            .map(|(_, &c)| c);
        if let Some(p) = best_partner {
            routes[r].push(p);
            per_county[p].push((r + 1) as u8);
        }
    }

    // Also add 1 nearby partner to any 2-county route where a central county appears later in scan order,
    // ensuring central counties receive extra caravan traffic without changing any route's unique head!
    let (mx, my) = (
        towns.iter().map(|p| p.0).sum::<i32>() as f32 / k.max(1) as f32,
        towns.iter().map(|p| p.1).sum::<i32>() as f32 / k.max(1) as f32,
    );
    if let Some((center_c, _)) = towns.iter().enumerate().min_by_key(|&(_, &(x, y))| {
        let dx = x as f32 - mx;
        let dy = y as f32 - my;
        ((dx * dx + dy * dy) * 16.0) as i32
    }) {
        let center_rank = scan_order.iter().position(|&c| c == center_c).unwrap();
        if per_county[center_c].len() < 2 {
            if let Some(r) = (0..route_count)
                .filter(|&r| {
                    let head_rank = scan_order.iter().position(|&c| c == routes[r][0]).unwrap();
                    head_rank < center_rank && !routes[r].contains(&center_c) && routes[r].len() <= 3
                })
                .min_by_key(|&r| dist2(towns[center_c], towns[routes[r][0]]))
            {
                routes[r].push(center_c);
                per_county[center_c].push((r + 1) as u8);
            }
        }
    }

    per_county
}

fn slot(world: &World) -> Vec<u8> {
    let mut planes = [[0; PLANE_LEN]; PLANE_COUNT];
    let towns = centres(world);
    let (orient, rx, ry, offset) = world.profile;
    let distance = |(a, b): Point, (x, y): Point| (a - x).pow(2) + (b - y).pow(2);

    // 1. Compute base land, river, rough, and county territory before placing sites & roads.
    let mut real_land = [false; PLANE_LEN];
    let mut wet = [false; PLANE_LEN];
    let mut rough = [false; PLANE_LEN];
    for y in 0..N {
        for x in 0..N {
            let i = idx(x, y);
            let (county, nearest) = towns.iter().enumerate().min_by_key(|&(_, &(tx, ty))| {
                distance((x, y), (tx, ty)) * 2 + i32::from(variant(x / 2 + tx, y / 2 + ty, world.slot, 9))
            }).unwrap();
            let near_town = distance((x, y), *nearest) <= 42;
            let swell = ((y + world.slot as i32) % 19 - 9).abs() - 4;
            let coast = ((x - 31) * 100 / (rx + swell / 2)).pow(2)
                + ((y - 31) * 100 / ry).pow(2);
            let (u, v) = if orient & 4 == 0 { (x, y) } else { (y, x) };
            let is_wet = (u - river_x(v, offset)).abs() <= (v > 40) as i32;
            let land = coast < 10_000 || near_town;
            real_land[i] = land;
            wet[i] = is_wet && !near_town;
            if land {
                planes[Plane::County as usize][i] = (county + 1) as u8;
            }
            let n = variant(x, y, world.slot, 16);
            let (tile_flags, bank, frame) = if !land || wet[i] {
                (flags::NO_COUNTY, 0, 22 + n % 8)
            } else if !near_town && noise(x / 3 + y / 9, y / 3, world.slot as u32 ^ 17) % 13 < 2 {
                rough[i] = true;
                let corner = (y % 2 + 2 * (x % 2)) as u8;
                (flags::ROUGH, 4, 4 * (n % 4) + corner)
            } else if !near_town && noise(x / 4, y / 4, world.slot as u32) % 10 < 3 {
                rough[i] = true;
                (flags::ROUGH, 8, 30 + n % 8)
            } else {
                (0, 0, 6 + n)
            };
            planes[Plane::Flags as usize][i] = tile_flags;
            planes[Plane::GfxBank as usize][i] = bank;
            planes[Plane::GfxIndex as usize][i] = frame;
        }
    }

    let place = |planes: &mut [[u8; PLANE_LEN]; PLANE_COUNT], (x, y), county, flags, bank, frame, marker| {
        let i = idx(x, y);
        planes[Plane::County as usize][i] = county;
        planes[Plane::Flags as usize][i] = flags;
        planes[Plane::GfxBank as usize][i] = bank;
        planes[Plane::GfxIndex as usize][i] = frame;
        planes[Plane::Marker as usize][i] = marker;
    };

    // 2. Stamp all fixed county footprints FIRST (towns, castles, farmland, dwelling plots, mines, smithy slot)
    // and mark them as strictly off-limits for road routing so roads NEVER cut through fields, pastures, or buildings!
    let route_markers = assign_merchant_routes(&towns);
    let mut blocked = [false; PLANE_LEN];
    let mut near_farm = [false; PLANE_LEN];
    let mut hubs: Vec<Point> = Vec::with_capacity(towns.len());

    for (c, &(x, y)) in towns.iter().enumerate() {
        let county = (c + 1) as u8;
        let markers = &route_markers[c];
        for dy in 0..2 {
            for dx in 0..2 {
                let n = (dy * 2 + dx) as usize;
                let town_marker = markers.get(n).copied().unwrap_or(0);
                let first = dx == 0 && dy == 0;
                place(&mut planes, (x + dx, y + dy), county, flags::CASTLE, 0, 6, town_marker);
                place(&mut planes, (x + 3 + dx, y - 2 + dy), county, flags::SETTLEMENT, 0, 6, if first { STARTS[c] } else { 0 });
                blocked[idx(x + dx, y + dy)] = true;
                blocked[idx(x + 3 + dx, y - 2 + dy)] = true;
                real_land[idx(x + dx, y + dy)] = true;
                real_land[idx(x + 3 + dx, y - 2 + dy)] = true;
            }
        }
        for dy in 2..6 {
            for dx in -2..3 {
                place(&mut planes, (x + dx, y + dy), county, flags::FARMLAND, 0, 6 + variant(x + dx, y + dy, world.slot, 4), 0);
                blocked[idx(x + dx, y + dy)] = true;
                real_land[idx(x + dx, y + dy)] = true;
                for (ox, oy) in DIRS {
                    let (fx, fy) = (x + dx + ox, y + dy + oy);
                    if (0..N).contains(&fx) && (0..N).contains(&fy) {
                        near_farm[idx(fx, fy)] = true;
                    }
                }
            }
        }
        for (dx, dy) in [(-2, -1), (-2, 0), (-1, -1), (-1, 1)] {
            place(&mut planes, (x + dx, y + dy), county, flags::PLOT, 0, 6, 0);
            blocked[idx(x + dx, y + dy)] = true;
            real_land[idx(x + dx, y + dy)] = true;
        }
        place(&mut planes, (x - 1, y - 3), county, flags::SETTLEMENT, 12, if c % 3 == 0 { 30 } else { 0 }, 0);
        blocked[idx(x - 1, y - 3)] = true;
        real_land[idx(x - 1, y - 3)] = true;
        // A clear tile beside farmland guarantees a usable weapons site.
        place(&mut planes, (x + 3, y + 2), county, 0, 0, 6, 0);
        blocked[idx(x + 3, y + 2)] = true;
        real_land[idx(x + 3, y + 2)] = true;

        // Dedicated 2-tile town-square road hub directly east of town anchor (x+1, y+1):
        // guarantees find_free_road_tile ALWAYS finds an open road tile at distance 1 from every town!
        let hub = (x + 2, y + 1);
        let hub2 = (x + 2, y);
        real_land[idx(hub.0, hub.1)] = true;
        real_land[idx(hub2.0, hub2.1)] = true;
        wet[idx(hub.0, hub.1)] = false;
        wet[idx(hub2.0, hub2.1)] = false;
        rough[idx(hub.0, hub.1)] = false;
        rough[idx(hub2.0, hub2.1)] = false;
        hubs.push(hub);
    }

    // 3. Build ONE fully connected, obstacle-free road network linking every county town hub
    // (Prim's MST + nearby regional loop edges for clean crossroads and short merchant loops).
    let mut roads = [false; PLANE_LEN];
    for &(hx, hy) in &hubs {
        roads[idx(hx, hy)] = true;
        roads[idx(hx, hy - 1)] = true;
    }

    let k = hubs.len();
    let mut in_tree = vec![false; k];
    let mut adj = vec![vec![false; k]; k];
    in_tree[0] = true;
    for _ in 1..k {
        let mut best_edge = None;
        let mut best_d = i32::MAX;
        for u in 0..k {
            if !in_tree[u] {
                continue;
            }
            for v in 0..k {
                if in_tree[v] {
                    continue;
                }
                let d = distance(hubs[u], hubs[v]);
                if d < best_d {
                    best_d = d;
                    best_edge = Some((u, v));
                }
            }
        }
        if let Some((u, v)) = best_edge {
            in_tree[v] = true;
            adj[u][v] = true;
            adj[v][u] = true;
            route_road(&mut roads, &blocked, &real_land, &wet, &rough, &near_farm, hubs[u], hubs[v]);
        }
    }

    // Add 2..=4 shortest non-tree loop roads so merchants travel in smooth rings instead of backtracking
    let mut extra_pairs: Vec<(i32, usize, usize)> = Vec::new();
    for u in 0..k {
        for v in (u + 1)..k {
            if !adj[u][v] {
                extra_pairs.push((distance(hubs[u], hubs[v]), u, v));
            }
        }
    }
    extra_pairs.sort_by_key(|&(d, u, v)| (d, u, v));
    let loops_wanted = if k >= 9 { 4 } else { 2 };
    for &(_, u, v) in extra_pairs.iter().take(loops_wanted) {
        route_road(&mut roads, &blocked, &real_land, &wet, &rough, &near_farm, hubs[u], hubs[v]);
    }

    // Stamp final connected road tiles with exact 4-neighbor connection masks!
    for y in 0..N {
        for x in 0..N {
            let i = idx(x, y);
            if !roads[i] {
                continue;
            }
            let arms = DIRS.iter().enumerate().fold(0, |mask, (d, &(dx, dy))| {
                let (a, b) = (x + dx, y + dy);
                mask | (((0..N).contains(&a) && (0..N).contains(&b) && roads[idx(a, b)]) as usize) << d
            });
            if planes[Plane::County as usize][i] == 0 {
                let (county, _) = towns.iter().enumerate().min_by_key(|&(_, &(tx, ty))| {
                    distance((x, y), (tx, ty))
                }).unwrap();
                planes[Plane::County as usize][i] = (county + 1) as u8;
            }
            planes[Plane::Flags as usize][i] = flags::ROAD;
            planes[Plane::GfxBank as usize][i] = 8;
            planes[Plane::GfxIndex as usize][i] = ROAD[arms];
        }
    }
    // Place every county's wood camp strictly at the edge of a forest.
    // Prefer an existing forest edge inside the county; if none exists, plant
    // a natural woodland grove directly flanking the camp on open meadow tiles.
    for (c, &(tx, ty)) in towns.iter().enumerate() {
        let county = (c + 1) as u8;
        let is_forest = |planes: &[[u8; PLANE_LEN]; PLANE_COUNT], x: i32, y: i32| -> bool {
            (0..N).contains(&x)
                && (0..N).contains(&y)
                && planes[Plane::Flags as usize][idx(x, y)] & flags::ROUGH != 0
                && planes[Plane::GfxBank as usize][idx(x, y)] == 8
        };
        let is_open_grass = |planes: &[[u8; PLANE_LEN]; PLANE_COUNT], x: i32, y: i32| -> bool {
            (2..N - 2).contains(&x)
                && (2..N - 2).contains(&y)
                && planes[Plane::County as usize][idx(x, y)] == county
                && planes[Plane::Flags as usize][idx(x, y)] == 0
                && !roads[idx(x, y)]
                && (x, y) != (tx + 3, ty + 2) // reserve weapons tile
        };
        let has_open_exit = |planes: &[[u8; PLANE_LEN]; PLANE_COUNT], x: i32, y: i32| -> bool {
            DIRS.iter().any(|&(dx, dy)| {
                let (nx, ny) = (x + dx, y + dy);
                if !(1..N - 1).contains(&nx) || !(1..N - 1).contains(&ny) {
                    return false;
                }
                let f = planes[Plane::Flags as usize][idx(nx, ny)];
                f & (flags::NO_COUNTY | flags::ROUGH) == 0
            })
        };

        // Phase 1: Search for an open grass tile in this county bordering an existing forest.
        let mut best: Option<(i32, Point)> = None;
        for y in 2..N - 2 {
            for x in 2..N - 2 {
                if !is_open_grass(&planes, x, y) || !has_open_exit(&planes, x, y) {
                    continue;
                }
                let adj_trees = DIRS.iter().filter(|&&(dx, dy)| is_forest(&planes, x + dx, y + dy)).count() as i32;
                if adj_trees == 0 {
                    continue;
                }
                let d2 = distance((x, y), (tx, ty));
                if d2 < 9 || d2 > 144 {
                    continue;
                }
                // Favor forest edges near the town with trees behind/NW of the camp (so trees frame the rear, not the front!)
                let back_trees = [(-1, 0), (0, -1)]
                    .iter()
                    .filter(|&&(dx, dy)| is_forest(&planes, x + dx, y + dy))
                    .count() as i32;
                let edge_bonus = if adj_trees == 2 { -12 } else if adj_trees == 1 { -4 } else { 8 }
                    - back_trees * 8;
                let score = d2 + edge_bonus;
                if best.is_none_or(|(bs, _)| score < bs) {
                    best = Some((score, (x, y)));
                }
            }
        }

        if let Some((_, pos)) = best {
            place(&mut planes, pos, county, flags::SETTLEMENT, 12, 20, 0);
            continue;
        }

        // Phase 2: No existing forest edge in this county — plant a natural woodland grove
        // directly behind the wood camp on open meadow tiles so every lumber camp sits on a forest edge.
        let mut camp_pos: Option<Point> = None;
        let mut best_d2 = i32::MAX;
        for y in 2..N - 2 {
            for x in 2..N - 2 {
                if !is_open_grass(&planes, x, y) {
                    continue;
                }
                let d2 = distance((x, y), (tx, ty));
                if !(9..=64).contains(&d2) {
                    continue;
                }
                let adj_open = DIRS.iter().filter(|&&(dx, dy)| is_open_grass(&planes, x + dx, y + dy)).count();
                if adj_open >= 2 && d2 < best_d2 {
                    best_d2 = d2;
                    camp_pos = Some((x, y));
                }
            }
        }
        let camp = camp_pos.unwrap_or((tx - 3, ty - 2));
        place(&mut planes, camp, county, flags::SETTLEMENT, 12, 20, 0);

        // Grow a small organic 4..=8 tile forest grove on open tiles facing away from the town
        let away_x = (camp.0 - tx).signum();
        let away_y = (camp.1 - ty).signum();
        let seed_dirs = [
            (if away_x != 0 { away_x } else { -1 }, 0),
            (0, if away_y != 0 { away_y } else { -1 }),
            (-away_x.signum(), 0),
            (0, -away_y.signum()),
        ];
        let mut planted = 0usize;
        let mut root = None;
        for (dx, dy) in seed_dirs {
            let (fx, fy) = (camp.0 + dx, camp.1 + dy);
            if is_open_grass(&planes, fx, fy) {
                let n = variant(fx, fy, world.slot, 8);
                place(&mut planes, (fx, fy), county, flags::ROUGH, 8, 30 + n, 0);
                root = Some((fx, fy));
                planted += 1;
                break;
            }
        }
        if let Some((rx, ry)) = root {
            let offsets = [
                (away_x, 0), (0, away_y), (away_x, away_y),
                (-away_y, away_x), (away_y, -away_x),
                (away_x * 2, 0), (0, away_y * 2),
                (-1, -1), (1, -1), (-1, 1), (1, 1),
            ];
            for (ox, oy) in offsets {
                if planted >= 6 {
                    break;
                }
                let (fx, fy) = (rx + ox, ry + oy);
                if (fx, fy) == camp || !is_open_grass(&planes, fx, fy) {
                    continue;
                }
                // Keep at least one clear exit around the wood camp
                let adj_to_camp = (fx - camp.0).abs() + (fy - camp.1).abs() == 1;
                if adj_to_camp && !has_open_exit(&planes, camp.0, camp.1) {
                    continue;
                }
                let n = variant(fx, fy, world.slot, 8);
                place(&mut planes, (fx, fy), county, flags::ROUGH, 8, 30 + n, 0);
                planted += 1;
            }
        }
    }
    // Keep documented boundary flags independent of art. Roads and land pass
    // through soft county lines; no county is enclosed by impassable tiles.
    for y in 1..N - 1 {
        for x in 1..N - 1 {
            let i = idx(x, y);
            let c = planes[Plane::County as usize][i];
            if c == 0 { continue; }
            let mut border = None;
            for (dir, &(dx, dy)) in DIRS.iter().enumerate() {
                let other = planes[Plane::County as usize][idx(x + dx, y + dy)];
                if other != 0 && other != c {
                    planes[Plane::Flags as usize][i] |= flags::BOUNDARY;
                    if c > other && border.is_none() { border = Some(dir as u8); }
                }
            }
            if let Some(dir) = border {
                if planes[Plane::Flags as usize][i] == flags::BOUNDARY {
                    planes[Plane::GfxBank as usize][i] = 8;
                    planes[Plane::GfxIndex as usize][i] = 124 + dir;
                } else if planes[Plane::Flags as usize][i] == flags::ROAD | flags::BOUNDARY {
                    let frame = &mut planes[Plane::GfxIndex as usize][i];
                    if let Some(base) = match *frame {
                        0 => Some(128),
                        1 => Some(132),
                        14 => Some(136),
                        _ => None,
                    } {
                        *frame = base + dir;
                    }
                }
            }
        }
    }
    let mut bytes = Vec::with_capacity(SLOT_LEN);
    bytes.extend(planes.into_iter().flatten());
    // Frame 22 is open water in both campaign zoom levels.
    bytes.resize(bytes.len() + LATTICE_LEN, 22);
    bytes
}

pub(super) fn maps() -> Vec<u8> {
    let mut data = vec![0; SLOT_COUNT * SLOT_LEN];
    for w in WORLDS {
        let start = w.slot * SLOT_LEN;
        data[start..start + SLOT_LEN].copy_from_slice(&slot(w));
    }
    data
}

fn map_card(slot: &MapSlot<'_>) -> (Grid, Grid) {
    let mut owners = Grid::new(128, 128);
    let mut relief = Grid::new(128, 128);
    for y in 0..128 {
        for x in 0..128 {
            let county = slot.county_at((x / 2) as usize, (y / 2) as usize);
            let f = slot.flags_at((x / 2) as usize, (y / 2) as usize);
            if f & flags::NO_COUNTY == 0 { owners.set(x, y, county); }
            let pen = if f & flags::NO_COUNTY != 0 {
                WATER + 2 + variant(x / 3, y / 2, 2, 2)
            } else if f & flags::CASTLE != 0 {
                13
            } else if f & flags::BOUNDARY != 0 {
                10
            } else if f & flags::ROUGH != 0 {
                11
            } else {
                12
            };
            relief.set(x, y, pen);
        }
    }
    (owners, relief)
}

pub(crate) fn minimaps(maps: &MapSet<'_>, group: usize) -> Option<Vec<u8>> {
    let slots = group * 4..group * 4 + 4;
    if !slots.clone().any(|s| maps.slot(s).is_ok_and(|map| !map.is_empty())) { return None; }
    let mut frames = Vec::with_capacity(20);
    for s in slots {
        let (owners, relief) = match maps.slot(s).ok().filter(|map| !map.is_empty()) {
            Some(map) => map_card(&map),
            None => (Grid::new(128, 128), Grid::new(128, 128)),
        };
        frames.extend([owners, relief]);
        // The format reserves five frames per map; the current minimap uses two.
        frames.extend((0..3).map(|_| Grid::new(1, 1)));
    }
    Some(pack_pl8(frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::victory::{TRACK_FIRST, TRACK_SECOND};
    use l2_scenario::newgame::{self, NewGame};
    use l2_view::chrome::Minimap;

    #[test]
    fn standalone_campaign_counties_have_connected_sites_and_enough_seats() {
        let raw = maps();
        let maps = MapSet::parse(&raw).unwrap();
        for chapter in TRACK_FIRST.iter().chain(&TRACK_SECOND[2..]) {
            let slot = maps.slot(chapter.scenario).unwrap();
            let name = MAP_NAMES[chapter.scenario];
            let setup = NewGame {
                slot: chapter.scenario,
                lords: 1 + chapter.ai_lords() as usize,
                campaign: true,
                ..NewGame::default()
            };
            let world = newgame::build(&slot, &setup).unwrap();
            assert!(world.player_start_count >= setup.lords, "{name}: not enough starting castles");
            let cards = minimaps(&maps, chapter.scenario / 4).unwrap();
            let card = Minimap::load(&cards, chapter.scenario).unwrap();
            let mut visited = [false; PLANE_LEN];
            let mut pending = vec![world.town_tile[1]];
            while let Some(i) = pending.pop() {
                if std::mem::replace(&mut visited[i], true) { continue; }
                let (x, y) = (i as i32 % N, i as i32 / N);
                for (dx, dy) in DIRS {
                    let (x, y) = (x + dx, y + dy);
                    if (0..N).contains(&x) && (0..N).contains(&y) {
                        let next = idx(x, y);
                        if !visited[next] && world.tiles.flags[next] & flags::IMPASSABLE == 0 {
                            pending.push(next);
                        }
                    }
                }
            }
            for c in 1..=world.county_count {
                let (x, y) = (world.anchor[c].0 as usize, world.anchor[c].1 as usize);
                assert!(world.town_tile[c] != 0 && visited[world.town_tile[c]], "{name}: county {c} town is unreachable");
                assert!(world.castle_tile[c] != 0 && visited[world.castle_tile[c]], "{name}: county {c} castle is unreachable");
                assert!(world.dwelling_plots[c].iter().all(|p| *p != 0), "{name}: missing dwelling plots in county {c}");
                assert!(world.has_resource[c][0] && world.has_resource[c][2], "{name}: missing production site in county {c}");
                assert_eq!(world.farm_tile_count[c], 20, "{name}: overlapping footprints in county {c}");
                assert_eq!(card.counties[(y * 2) * 128 + (x * 2)], c as u8, "{name}: bad minimap in county {c}");
                // Every wood camp must sit directly adjacent to a real forest tile!
                let wood_tile = (0..PLANE_LEN).find(|&t| {
                    world.tiles.county[t] == c as u8
                        && world.tiles.flags[t] & flags::SETTLEMENT != 0
                        && matches!(
                            l2_kingdom::industry::map_toggle_for_graphic(world.tiles.content[t]),
                            Some(l2_kingdom::industry::MapToggle::Industry(l2_kingdom::tables::Commodity::Wood))
                        )
                });
                let wt = wood_tile.unwrap_or_else(|| panic!("{name}: county {c} missing wood camp"));
                let (wx, wy) = (wt as i32 % N, wt as i32 / N);
                let borders_forest = DIRS.iter().any(|&(dx, dy)| {
                    let (nx, ny) = (wx + dx, wy + dy);
                    (0..N).contains(&nx)
                        && (0..N).contains(&ny)
                        && world.tiles.flags[idx(nx, ny)] & flags::ROUGH != 0
                        && (world.tiles.bank[idx(nx, ny)] & l2_kingdom::map::BANK_SELECTOR)
                            != l2_kingdom::map::BANK_MOUNTAIN
                });
                assert!(borders_forest, "{name}: county {c} wood camp at ({wx},{wy}) is not next to a forest");
            }
            // Verify ALL roads form a single unbroken connected network and never overwrite farmland.
            let mut road_seen = [false; PLANE_LEN];
            let mut road_comps = 0usize;
            for i in 0..PLANE_LEN {
                let f = world.tiles.flags[i];
                assert!(
                    !(f & flags::ROAD != 0 && f & flags::FARMLAND != 0),
                    "{name}: road overlaps farmland at tile {i}"
                );
                if f & flags::ROAD != 0 && !road_seen[i] {
                    road_comps += 1;
                    let mut stack = vec![i];
                    road_seen[i] = true;
                    while let Some(cur) = stack.pop() {
                        let (cx, cy) = (cur as i32 % N, cur as i32 / N);
                        for (dx, dy) in DIRS {
                            let (nx, ny) = (cx + dx, cy + dy);
                            if (0..N).contains(&nx) && (0..N).contains(&ny) {
                                let ni = idx(nx, ny);
                                if world.tiles.flags[ni] & flags::ROAD != 0 && !road_seen[ni] {
                                    road_seen[ni] = true;
                                    stack.push(ni);
                                }
                            }
                        }
                    }
                }
            }
            assert_eq!(road_comps, 1, "{name}: roads must form one connected network");
        }
    }
}
