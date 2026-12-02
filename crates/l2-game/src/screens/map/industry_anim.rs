//! Procedural living worker & machine micro-animations for campaign industry sites:
//! - **Blacksmith (Weapons):** Subtly drifting chimney smoke plume (faint ember wisp
//!   when banked/idle, rich continuous smoke when active), flickering forge hearth
//!   firelight, and a tiny blacksmith hammering glowing steel on the anvil with
//!   ballistic sparks and occasional water-barrel steam puffs.
//! - **Iron Mine:** Flickering portal lantern and a loaded wooden minecart pushed
//!   by a tiny walking miner emerging smoothly from the dark mine mouth along the
//!   wooden rail tracks, unloading iron ore chunks, and rolling back underground.
//! - **Lumber Yard (Wood):** Spinning circular saw spraying sawdust with a tiny
//!   sawyer feeding a timber beam, a swinging crane hoist lifting logs, and a
//!   little woodcutter chopping with flying woodchips.
//! - **Stone Quarry:** Hoist crane winching freshly cut limestone blocks up out of
//!   the deep sunken pit to a waiting quarryman on the rim.
//!
//! All animations are stateful, non-repeating procedural micro-simulations driven
//! by independent per-site RNGs (never synced canned GIF loops) and only tick/draw
//! for sites on the active map.

use l2_kingdom::industry::{self, MapToggle};
use l2_kingdom::map::{self, flags, CampaignMap, SiteState, MAP_DIM, MAP_TILES};
use l2_kingdom::tables::Commodity;
use l2_view::campaign::{self, Viewport, Zoom};
use l2_view::detail::SCALE;
use l2_view::{Canvas, Clip};

#[inline]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = if *state == 0 { 0x9e37_79b1 } else { *state };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

#[inline]
fn rand_f32(state: &mut u32) -> f32 {
    (xorshift32(state) & 0xFFFF) as f32 * (1.0 / 65535.0)
}

#[inline]
fn tile_to_phys(tx: f32, ty: f32, view: Viewport, zoom: &Zoom) -> (f32, f32) {
    let s = SCALE as f32;
    let lx = zoom.view_x as f32
        + (32.0 - view.col as f32) * zoom.pitch as f32
        + (tx - ty) * zoom.half_pitch as f32;
    let ly = zoom.view_y as f32
        + (2.0 - view.row as f32) * zoom.row_step as f32
        + (tx + ty) * zoom.row_step as f32;
    (lx * s, ly * s)
}

#[derive(Clone, Copy)]
struct Particle {
    /// Position in sprite-normalized `(u, v)` coordinates relative to site's `256x256` cell.
    u: f32,
    v: f32,
    vu: f32,
    vv: f32,
    age: f32,
    life: f32,
    radius: f32,
    rgb: [u8; 3],
    max_alpha: f32,
    gravity: f32,
    expand: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MinePhase {
    Underground,
    Emerging,
    Unloading,
    Returning,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SmithPhase {
    Hammering,
    Heating,
    Quenching,
}

#[derive(Clone)]
struct SiteAnim {
    tile: usize,
    tx: u8,
    ty: u8,
    kind: Commodity,
    working: bool,
    wrecked: bool,
    rng: u32,
    // Shared general phase / timers
    tick_acc: f32,
    smoke_cd: f32,
    // Blacksmith state
    smith_phase: SmithPhase,
    smith_timer: u16,
    strikes_left: u8,
    hammer_t: f32,
    // Iron mine cart state
    mine_phase: MinePhase,
    mine_pos: f32, // 0.0 = inside dark tunnel, 1.0 = outer end of rail tracks
    mine_wait: u16,
    // Lumber yard crane & woodcutter state
    saw_t: f32,
    crane_pos: f32, // 0.0 = down at logs, 1.0 = hoisted up
    crane_dir: f32,
    crane_wait: u16,
    chop_t: f32,
    // Quarry hoist state
    quarry_pos: f32, // 0.0 = deep in pit, 1.0 = at rim
    quarry_dir: f32,
    quarry_wait: u16,
    // Active smoke, steam, sparks, sawdust & ore particles
    particles: Vec<Particle>,
}

/// Persistent visual-only procedural animation simulation for all campaign industry sites.
pub(super) struct IndustryAnimSim {
    signature: u64,
    sites: Vec<SiteAnim>,
}

impl IndustryAnimSim {
    pub(super) fn new() -> Self {
        Self { signature: u64::MAX, sites: Vec::new() }
    }

    fn compute_signature(map: &CampaignMap) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for i in 0..MAP_TILES {
            if map.flags[i] & flags::SETTLEMENT != 0 {
                let t = map.terrain[i];
                if let Some(MapToggle::Industry(_)) = industry::map_toggle_for_graphic(t) {
                    h ^= ((i as u64) << 8) | u64::from(t);
                    h = h.wrapping_mul(0x1000_0000_01b3);
                }
            }
        }
        h
    }

    /// Synchronizes active/idle/wrecked industry sites from the campaign map, preserving
    /// ongoing smoke plumes, cart trips, and worker cycles smoothly across state changes.
    pub(super) fn sync(&mut self, map: &CampaignMap) {
        let sig = Self::compute_signature(map);
        if sig == self.signature {
            return;
        }
        self.signature = sig;

        let prev = std::mem::take(&mut self.sites);
        for ty in 0..MAP_DIM {
            for tx in 0..MAP_DIM {
                let tile = ty * MAP_DIM + tx;
                if map.flags[tile] & flags::SETTLEMENT == 0 {
                    continue;
                }
                let terr = map.terrain[tile];
                let Some(MapToggle::Industry(kind)) = industry::map_toggle_for_graphic(terr) else {
                    continue;
                };
                let state = map::industry_state(terr).map(|(_, s)| s);
                let working = matches!(state, Some(SiteState::Working));
                let wrecked = matches!(state, Some(SiteState::Wrecked));

                if let Some(mut old) = prev.iter().find(|s| s.tile == tile && s.kind == kind).cloned() {
                    old.working = working;
                    old.wrecked = wrecked;
                    self.sites.push(old);
                    continue;
                }

                let mut rng = (tx as u32)
                    .wrapping_mul(0x9e37_79b1)
                    ^ (ty as u32).wrapping_mul(0x85eb_ca6b)
                    ^ (kind as u32).wrapping_mul(0xc2b2_ae35)
                    ^ 0x3b71_92a5;
                let mut anim = SiteAnim {
                    tile,
                    tx: tx as u8,
                    ty: ty as u8,
                    kind,
                    working,
                    wrecked,
                    rng,
                    tick_acc: rand_f32(&mut rng) * 60.0,
                    smoke_cd: 2.0 + rand_f32(&mut rng) * 8.0,
                    smith_phase: SmithPhase::Hammering,
                    smith_timer: 0,
                    strikes_left: 3 + (xorshift32(&mut rng) % 3) as u8,
                    hammer_t: rand_f32(&mut rng),
                    mine_phase: MinePhase::Emerging,
                    mine_pos: 0.25 + rand_f32(&mut rng) * 0.55,
                    mine_wait: 0,
                    saw_t: rand_f32(&mut rng) * 6.28,
                    crane_pos: rand_f32(&mut rng),
                    crane_dir: 1.0,
                    crane_wait: 0,
                    chop_t: rand_f32(&mut rng),
                    quarry_pos: 0.2 + rand_f32(&mut rng) * 0.6,
                    quarry_dir: 1.0,
                    quarry_wait: 0,
                    particles: Vec::with_capacity(24),
                };
                anim.rng = rng;
                // Pre-seed a few subtle chimney smoke puffs on blacksmiths so the very first
                // frame already shows a natural rising smoke plume!
                if kind == Commodity::Weapons && !wrecked {
                    let count = if working { 8 } else { 4 };
                    for k in 0..count {
                        let age = (k as f32 + 0.4) * 11.0;
                        let life = 98.0;
                        let frac = age / life;
                        anim.particles.push(Particle {
                            u: 0.295 + frac * 0.16 + (rand_f32(&mut anim.rng) - 0.5) * 0.02,
                            v: 0.165 - frac * 0.30,
                            vu: 0.0015 + (rand_f32(&mut anim.rng) - 0.5) * 0.0005,
                            vv: -0.0029 - rand_f32(&mut anim.rng) * 0.0006,
                            age,
                            life,
                            radius: (if working { 4.2 } else { 3.2 }) + age * 0.075,
                            rgb: if working { [208, 204, 196] } else { [222, 220, 214] },
                            max_alpha: if working { 168.0 } else { 96.0 },
                            gravity: 0.0,
                            expand: 0.075,
                        });
                    }
                }
                self.sites.push(anim);
            }
        }
    }

    /// True if any visible non-wrecked industry site needs continuous animation repainting.
    pub(super) fn has_visible_active(&self, screen: &super::MapScreen, ctx: &crate::screen::Ctx) -> bool {
        if screen.zoom.id == campaign::FAR.id {
            return false;
        }
        let clip = Clip::new(0, 24, 480, 480);
        let s = SCALE as f32;
        let cx0 = clip.x0 as f32 * s - 96.0;
        let cy0 = clip.y0 as f32 * s - 96.0;
        let cx1 = clip.x1 as f32 * s + 96.0;
        let cy1 = clip.y1 as f32 * s + 96.0;
        for site in &self.sites {
            if site.wrecked {
                continue;
            }
            // Blacksmiths always emit subtle banked chimney wisps; other sites animate when working
            if !site.working && site.kind != Commodity::Weapons {
                continue;
            }
            if ctx.game.hides_tile(site.tile) {
                continue;
            }
            let (px, py) = tile_to_phys(site.tx as f32, site.ty as f32, screen.view, &screen.zoom);
            if px >= cx0 && px <= cx1 && py >= cy0 && py <= cy1 {
                return true;
            }
        }
        false
    }

    /// Advance every industry site's procedural micro-simulation by one frame tick.
    pub(super) fn step(&mut self, map: &CampaignMap) {
        self.sync(map);
        for site in &mut self.sites {
            if site.wrecked {
                site.particles.clear();
                continue;
            }
            site.tick_acc += 1.0;

            // Step existing particles (smoke, steam, sparks, sawdust, falling ore)
            let mut i = 0;
            while i < site.particles.len() {
                let p = &mut site.particles[i];
                p.age += 1.0;
                if p.age >= p.life {
                    site.particles.swap_remove(i);
                    continue;
                }
                p.u += p.vu;
                p.v += p.vv;
                p.vv += p.gravity;
                if p.gravity == 0.0 {
                    // Gentle organic wind sway on rising smoke & steam
                    p.vu += ((site.tick_acc * 0.05 + p.age * 0.08).sin()) * 0.00004;
                    p.radius += p.expand;
                }
                i += 1;
            }

            match site.kind {
                Commodity::Weapons => step_blacksmith(site),
                Commodity::Iron => step_iron_mine(site),
                Commodity::Wood => step_lumber_yard(site),
                Commodity::Stone => step_quarry(site),
            }
        }
    }
}

fn step_blacksmith(site: &mut SiteAnim) {
    // 1. Subtle drifting chimney smoke plume (banked thin wisps when idle, steady smoke when active)
    site.smoke_cd -= 1.0;
    if site.smoke_cd <= 0.0 {
        site.smoke_cd = if site.working {
            6.5 + rand_f32(&mut site.rng) * 5.0
        } else {
            18.0 + rand_f32(&mut site.rng) * 12.0
        };
        if site.particles.len() < 30 {
            let shade = if site.working {
                194 + (xorshift32(&mut site.rng) % 28) as u8
            } else {
                214 + (xorshift32(&mut site.rng) % 22) as u8
            };
            site.particles.push(Particle {
                u: 0.295 + (rand_f32(&mut site.rng) - 0.5) * 0.018,
                v: 0.165,
                vu: 0.0014 + rand_f32(&mut site.rng) * 0.0007,
                vv: -0.0028 - rand_f32(&mut site.rng) * 0.0007,
                age: 0.0,
                life: 92.0 + rand_f32(&mut site.rng) * 34.0,
                radius: if site.working { 4.0 } else { 3.0 },
                rgb: [shade, shade.saturating_sub(3), shade.saturating_sub(7)],
                max_alpha: if site.working { 166.0 } else { 96.0 },
                gravity: 0.0,
                expand: 0.075,
            });
        }
    }

    if !site.working {
        return;
    }

    // 2. Animated blacksmith hammering at the anvil -> heating in hearth -> quenching in water tub!
    match site.smith_phase {
        SmithPhase::Hammering => {
            let prev_t = site.hammer_t;
            site.hammer_t += 0.052; // ~19 ticks per deliberate hammer swing
            // Impact at hammer_t crossing 0.62 -> burst of golden-orange anvil sparks!
            if prev_t < 0.62 && site.hammer_t >= 0.62 {
                let spark_n = 4 + (xorshift32(&mut site.rng) % 3) as usize;
                for _ in 0..spark_n {
                    if site.particles.len() < 32 {
                        let ang = -std::f32::consts::FRAC_PI_2 + (rand_f32(&mut site.rng) - 0.5) * 2.4;
                        let spd = 0.004 + rand_f32(&mut site.rng) * 0.006;
                        site.particles.push(Particle {
                            u: 0.535 + (rand_f32(&mut site.rng) - 0.5) * 0.015,
                            v: 0.785,
                            vu: ang.cos() * spd,
                            vv: ang.sin() * spd - 0.003,
                            age: 0.0,
                            life: 14.0 + rand_f32(&mut site.rng) * 10.0,
                            radius: 1.15,
                            rgb: [255, 198 + (xorshift32(&mut site.rng) % 52) as u8, 68],
                            max_alpha: 245.0,
                            gravity: 0.00055,
                            expand: 0.0,
                        });
                    }
                }
            }
            if site.hammer_t >= 1.0 {
                site.hammer_t -= 1.0;
                site.strikes_left = site.strikes_left.saturating_sub(1);
                if site.strikes_left == 0 {
                    if xorshift32(&mut site.rng) % 3 == 0 {
                        site.smith_phase = SmithPhase::Quenching;
                        site.smith_timer = 32 + (xorshift32(&mut site.rng) % 24) as u16;
                    } else {
                        site.smith_phase = SmithPhase::Heating;
                        site.smith_timer = 45 + (xorshift32(&mut site.rng) % 40) as u16;
                    }
                }
            }
        }
        SmithPhase::Heating => {
            if site.smith_timer > 0 {
                site.smith_timer -= 1;
            } else {
                site.smith_phase = SmithPhase::Hammering;
                site.strikes_left = 3 + (xorshift32(&mut site.rng) % 4) as u8;
                site.hammer_t = 0.0;
            }
        }
        SmithPhase::Quenching => {
            // Release tiny white steam puffs rising from the water barrel at (0.65, 0.75)!
            if site.smith_timer % 7 == 0 && site.particles.len() < 32 {
                site.particles.push(Particle {
                    u: 0.648 + (rand_f32(&mut site.rng) - 0.5) * 0.02,
                    v: 0.745,
                    vu: (rand_f32(&mut site.rng) - 0.5) * 0.0008,
                    vv: -0.0032 - rand_f32(&mut site.rng) * 0.001,
                    age: 0.0,
                    life: 28.0 + rand_f32(&mut site.rng) * 14.0,
                    radius: 1.6,
                    rgb: [242, 246, 252],
                    max_alpha: 155.0,
                    gravity: 0.0,
                    expand: 0.045,
                });
            }
            if site.smith_timer > 0 {
                site.smith_timer -= 1;
            } else {
                site.smith_phase = SmithPhase::Hammering;
                site.strikes_left = 3 + (xorshift32(&mut site.rng) % 3) as u8;
                site.hammer_t = 0.0;
            }
        }
    }
}

fn step_iron_mine(site: &mut SiteAnim) {
    if !site.working {
        return;
    }
    match site.mine_phase {
        MinePhase::Underground => {
            if site.mine_wait > 0 {
                site.mine_wait -= 1;
            } else {
                site.mine_phase = MinePhase::Emerging;
                site.mine_pos = 0.0;
            }
        }
        MinePhase::Emerging => {
            site.mine_pos += 0.0085;
            if site.mine_pos >= 1.0 {
                site.mine_pos = 1.0;
                site.mine_phase = MinePhase::Unloading;
                site.mine_wait = 52 + (xorshift32(&mut site.rng) % 36) as u16;
            }
        }
        MinePhase::Unloading => {
            // Drop occasional dark iron-ore chunks onto the ore pile while unloading!
            if site.mine_wait % 12 == 0 && site.particles.len() < 16 {
                site.particles.push(Particle {
                    u: 0.24 + (rand_f32(&mut site.rng) - 0.5) * 0.02,
                    v: 0.76,
                    vu: -0.0025 - rand_f32(&mut site.rng) * 0.002,
                    vv: -0.004 - rand_f32(&mut site.rng) * 0.002,
                    age: 0.0,
                    life: 16.0,
                    radius: 1.5,
                    rgb: [72, 76, 84],
                    max_alpha: 240.0,
                    gravity: 0.00055,
                    expand: 0.0,
                });
            }
            if site.mine_wait > 0 {
                site.mine_wait -= 1;
            } else {
                site.mine_phase = MinePhase::Returning;
            }
        }
        MinePhase::Returning => {
            site.mine_pos -= 0.010;
            if site.mine_pos <= 0.0 {
                site.mine_pos = 0.0;
                site.mine_phase = MinePhase::Underground;
                site.mine_wait = 75 + (xorshift32(&mut site.rng) % 95) as u16;
            }
        }
    }
}

fn step_lumber_yard(site: &mut SiteAnim) {
    if !site.working {
        return;
    }
    // 1. Spinning circular saw + subtle golden sawdust flecks
    site.saw_t += 0.34;
    if (site.tick_acc as u32) % 9 == 0 && site.particles.len() < 20 {
        site.particles.push(Particle {
            u: 0.42 + (rand_f32(&mut site.rng) - 0.5) * 0.02,
            v: 0.62,
            vu: (rand_f32(&mut site.rng) - 0.35) * 0.0035,
            vv: -0.0028 - rand_f32(&mut site.rng) * 0.002,
            age: 0.0,
            life: 16.0 + rand_f32(&mut site.rng) * 8.0,
            radius: 1.1,
            rgb: [226, 184, 112],
            max_alpha: 205.0,
            gravity: 0.00038,
            expand: 0.0,
        });
    }

    // 2. Crane hoist smoothly lifting and lowering a cut timber log
    if site.crane_wait > 0 {
        site.crane_wait -= 1;
    } else {
        site.crane_pos += site.crane_dir * 0.008;
        if site.crane_pos >= 1.0 {
            site.crane_pos = 1.0;
            site.crane_dir = -1.0;
            site.crane_wait = 38 + (xorshift32(&mut site.rng) % 32) as u16;
        } else if site.crane_pos <= 0.0 {
            site.crane_pos = 0.0;
            site.crane_dir = 1.0;
            site.crane_wait = 44 + (xorshift32(&mut site.rng) % 40) as u16;
        }
    }

    // 3. Little woodcutter chopping rhythmically with flying woodchips on the front-left clearing
    let prev_c = site.chop_t;
    site.chop_t += 0.036;
    if prev_c < 0.65 && site.chop_t >= 0.65 && site.particles.len() < 24 {
        for _ in 0..3 {
            site.particles.push(Particle {
                u: 0.285,
                v: 0.815,
                vu: (rand_f32(&mut site.rng) - 0.5) * 0.0048,
                vv: -0.0038 - rand_f32(&mut site.rng) * 0.0025,
                age: 0.0,
                life: 16.0,
                radius: 1.3,
                rgb: [226, 182, 114],
                max_alpha: 235.0,
                gravity: 0.00048,
                expand: 0.0,
            });
        }
    }
    if site.chop_t >= 1.0 {
        site.chop_t -= 1.0;
    }
}

fn step_quarry(site: &mut SiteAnim) {
    if !site.working {
        return;
    }
    if site.quarry_wait > 0 {
        site.quarry_wait -= 1;
    } else {
        site.quarry_pos += site.quarry_dir * 0.0065;
        if site.quarry_pos >= 1.0 {
            site.quarry_pos = 1.0;
            site.quarry_dir = -1.0;
            site.quarry_wait = 48 + (xorshift32(&mut site.rng) % 36) as u16;
        } else if site.quarry_pos <= 0.0 {
            site.quarry_pos = 0.0;
            site.quarry_dir = 1.0;
            site.quarry_wait = 54 + (xorshift32(&mut site.rng) % 44) as u16;
        }
    }
}

/// Paint all visible living industry micro-animations at 3x native detail resolution.
pub(super) fn draw_all(
    sim: &IndustryAnimSim,
    canvas: &mut Canvas,
    ctx: &crate::screen::Ctx,
    view: Viewport,
    zoom: &Zoom,
    clip: Clip,
) {
    if !canvas.has_detail() || zoom.set != 0 || sim.sites.is_empty() {
        return;
    }
    let s = SCALE as f32;
    let phys_clip = (
        clip.x0.max(0) * SCALE as i32,
        clip.y0.max(0) * SCALE as i32,
        clip.x1 * SCALE as i32,
        clip.y1 * SCALE as i32,
    );

    for site in &sim.sites {
        if site.wrecked || ctx.game.hides_tile(site.tile) {
            continue;
        }
        let (cx, cy) = tile_to_phys(site.tx as f32, site.ty as f32, view, zoom);
        let (sz_log, foot_dy) = match site.kind {
            Commodity::Stone => (66.0_f32, 17.0_f32),
            Commodity::Iron => (56.0_f32, 10.0_f32),
            Commodity::Wood => (52.0_f32, 10.0_f32),
            Commodity::Weapons => (52.0_f32, 10.0_f32),
        };
        let sz = sz_log * s;
        let x0 = cx - sz * 0.5;
        let y0 = cy + foot_dy * s - sz;
        if x0 + sz < phys_clip.0 as f32 - 48.0
            || x0 > phys_clip.2 as f32 + 48.0
            || y0 + sz < phys_clip.1 as f32 - 48.0
            || y0 > phys_clip.3 as f32 + 48.0
        {
            continue;
        }

        match site.kind {
            Commodity::Weapons => draw_blacksmith(canvas, site, x0, y0, sz, phys_clip),
            Commodity::Iron => draw_iron_mine(canvas, site, x0, y0, sz, phys_clip),
            Commodity::Wood => draw_lumber_yard(canvas, site, x0, y0, sz, phys_clip),
            Commodity::Stone => draw_quarry(canvas, site, x0, y0, sz, phys_clip),
        }

        // Draw all active soft smoke puffs, steam, sparks, sawdust & ore particles
        for p in &site.particles {
            let px = x0 + p.u * sz;
            let py = y0 + p.v * sz;
            let t = (p.age / p.life).clamp(0.0, 1.0);
            // Smooth fade-in then natural soft fade-out
            let env = if t < 0.12 { t / 0.12 } else { (1.0 - (t - 0.12) / 0.88).powf(1.25) };
            let alpha = (p.max_alpha * env).clamp(0.0, 255.0);
            if alpha >= 2.0 {
                draw_soft_disc(canvas, px, py, p.radius, p.rgb, alpha, phys_clip);
            }
        }
    }
}

#[inline]
fn put_px(canvas: &mut Canvas, x: i32, y: i32, rgb: [u8; 3], a: u8, clip: (i32, i32, i32, i32)) {
    if a > 0 && x >= clip.0 && x < clip.2 && y >= clip.1 && y < clip.3 {
        canvas.detail_sample(x, y, rgb, a);
    }
}

fn draw_soft_disc(
    canvas: &mut Canvas,
    cx: f32,
    cy: f32,
    r: f32,
    rgb: [u8; 3],
    peak_alpha: f32,
    clip: (i32, i32, i32, i32),
) {
    let ri = r.ceil() as i32;
    let ix = cx.round() as i32;
    let iy = cy.round() as i32;
    let inv_r2 = 1.0 / (r * r).max(0.5);
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let d2 = (dx * dx + dy * dy) as f32 * inv_r2;
            if d2 < 1.0 {
                let falloff = (1.0 - d2) * (1.0 - d2 * 0.55);
                let a = (peak_alpha * falloff) as u8;
                put_px(canvas, ix + dx, iy + dy, rgb, a, clip);
            }
        }
    }
}

fn draw_line(
    canvas: &mut Canvas,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    rgb: [u8; 3],
    a: u8,
    thick: bool,
    clip: (i32, i32, i32, i32),
) {
    let steps = (bx - ax).hypot(by - ay).ceil().max(1.0) as i32;
    for k in 0..=steps {
        let t = k as f32 / steps as f32;
        let x = (ax + (bx - ax) * t).round() as i32;
        let y = (ay + (by - ay) * t).round() as i32;
        put_px(canvas, x, y, rgb, a, clip);
        if thick {
            put_px(canvas, x + 1, y, rgb, a, clip);
            put_px(canvas, x, y + 1, rgb, a, clip);
        }
    }
}

/// Draw a tiny painterly medieval worker figure (legs, tunic/apron, head, hat/hair, animated tool arm).
#[allow(clippy::too_many_arguments)]
fn draw_tiny_worker(
    canvas: &mut Canvas,
    fx: f32,
    fy: f32,
    tunic: [u8; 3],
    hat: [u8; 3],
    facing_right: bool,
    walk_phase: f32,
    arm_angle: f32,
    tool_len: f32,
    tool_head: Option<[u8; 3]>,
    clip: (i32, i32, i32, i32),
) {
    let ix = fx.round() as i32;
    let iy = fy.round() as i32;
    let dir = if facing_right { 1.0_f32 } else { -1.0_f32 };
    let outline = [34, 24, 18];
    let skin = [226, 184, 146];
    let boots = [68, 48, 32];

    // Tiny ground shadow
    for dx in -3..=4 {
        put_px(canvas, ix + dx, iy + 1, [24, 30, 16], 72, clip);
    }

    // Animated legs (slight stride when walking)
    let stride = (walk_phase.sin() * 2.0).round() as i32;
    for dy in 0..5 {
        put_px(canvas, ix - 1 + stride / 2, iy - dy, boots, 255, clip);
        put_px(canvas, ix + 1 - stride / 2, iy - dy, boots, 255, clip);
    }

    // Torso / tunic (5x6 physical px)
    for dy in 4i32..10 {
        for dx in -2i32..=2 {
            let edge = dx.abs() == 2;
            let c = if edge { outline } else { tunic };
            put_px(canvas, ix + dx, iy - dy, c, 255, clip);
        }
    }

    // Head + cap/hair
    for dy in 10..13 {
        for dx in -1..=1 {
            put_px(canvas, ix + dx, iy - dy, skin, 255, clip);
        }
    }
    for dx in -2..=2 {
        put_px(canvas, ix + dx, iy - 13, hat, 255, clip);
    }
    put_px(canvas, ix - 1, iy - 14, hat, 240, clip);
    put_px(canvas, ix, iy - 14, hat, 255, clip);
    put_px(canvas, ix + 1, iy - 14, hat, 240, clip);

    // Swinging working arm + tool (hammer / axe / pushing arm)
    let sh_x = fx + dir * 1.5;
    let sh_y = fy - 8.5;
    let hand_x = sh_x + dir * arm_angle.cos() * 4.5;
    let hand_y = sh_y + arm_angle.sin() * 4.5;
    draw_line(canvas, sh_x, sh_y, hand_x, hand_y, skin, 255, true, clip);
    if tool_len > 0.5 {
        let tip_x = hand_x + dir * (arm_angle - 0.25).cos() * tool_len;
        let tip_y = hand_y + (arm_angle - 0.25).sin() * tool_len;
        draw_line(canvas, hand_x, hand_y, tip_x, tip_y, [120, 84, 48], 255, false, clip);
        if let Some(head_rgb) = tool_head {
            let tx = tip_x.round() as i32;
            let ty = tip_y.round() as i32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    put_px(canvas, tx + dx, ty + dy, head_rgb, 255, clip);
                }
            }
        }
    }
}

fn draw_blacksmith(
    canvas: &mut Canvas,
    site: &SiteAnim,
    x0: f32,
    y0: f32,
    sz: f32,
    clip: (i32, i32, i32, i32),
) {
    // Flickering warm forge firelight inside the arched stone hearth
    let flicker = 0.72
        + 0.18 * (site.tick_acc * 0.23).sin()
        + 0.10 * (site.tick_acc * 0.41 + 1.3).cos();
    let hearth_a = if site.working { 92.0 * flicker } else { 36.0 * flicker };
    draw_soft_disc(canvas, x0 + 0.36 * sz, y0 + 0.65 * sz, 9.5, [255, 168, 48], hearth_a, clip);
    if site.working {
        // Warm glow reflecting onto the flagstones & anvil
        draw_soft_disc(canvas, x0 + 0.45 * sz, y0 + 0.76 * sz, 11.0, [255, 138, 36], 34.0 * flicker, clip);
    }

    if !site.working {
        return;
    }

    // Glowing hot iron bar resting on the anvil during hammering
    if site.smith_phase == SmithPhase::Hammering {
        let ax = (x0 + 0.535 * sz).round() as i32;
        let ay = (y0 + 0.785 * sz).round() as i32;
        for dx in -2..=2 {
            put_px(canvas, ax + dx, ay, [255, 128, 28], 240, clip);
        }
        put_px(canvas, ax, ay - 1, [255, 224, 96], 230, clip);
    }

    // Animated blacksmith standing beside the anvil/hearth/quench barrel
    let (wu, wv, face_r, arm_ang) = match site.smith_phase {
        SmithPhase::Hammering => {
            // Smooth raise (0..0.48), crisp downward strike (0.48..0.64), brief rebound
            let ang = if site.hammer_t < 0.48 {
                -0.15 - (site.hammer_t / 0.48) * 1.35
            } else if site.hammer_t < 0.64 {
                -1.50 + ((site.hammer_t - 0.48) / 0.16) * 1.95
            } else {
                0.45 - ((site.hammer_t - 0.64) / 0.36) * 0.60
            };
            (0.465, 0.815, true, ang)
        }
        SmithPhase::Heating => {
            let sway = (site.tick_acc * 0.12).sin() * 0.15;
            (0.425, 0.765, false, -0.1 + sway)
        }
        SmithPhase::Quenching => {
            let dip = (site.tick_acc * 0.18).sin() * 0.2;
            (0.585, 0.795, true, 0.35 + dip)
        }
    };
    draw_tiny_worker(
        canvas,
        x0 + wu * sz,
        y0 + wv * sz,
        [88, 56, 38],  // heavy leather blacksmith apron
        [52, 42, 34],  // dark hair/cap
        face_r,
        0.0,
        arm_ang,
        if site.smith_phase == SmithPhase::Hammering { 5.5 } else { 4.0 },
        Some([148, 154, 162]),
        clip,
    );
}

fn draw_iron_mine(
    canvas: &mut Canvas,
    site: &SiteAnim,
    x0: f32,
    y0: f32,
    sz: f32,
    clip: (i32, i32, i32, i32),
) {
    // Warm flickering portal oil lantern
    let flicker = 0.78 + 0.22 * (site.tick_acc * 0.19).sin();
    let lan_a = if site.working { 105.0 * flicker } else { 46.0 * flicker };
    draw_soft_disc(canvas, x0 + 0.575 * sz, y0 + 0.56 * sz, 7.5, [255, 204, 88], lan_a, clip);

    if !site.working || site.mine_phase == MinePhase::Underground {
        return;
    }

    // Interpolate along exact painted wooden minecart tracks: portal (0.50, 0.62) -> outer end (0.21, 0.83)
    let p = site.mine_pos.clamp(0.0, 1.0);
    let cu = 0.50 + (0.21 - 0.50) * p;
    let cv = 0.62 + (0.83 - 0.62) * p;
    // Fade cart smoothly as it emerges from inside the dark mine portal (p in 0.0..0.18)
    let vis = (p / 0.18).clamp(0.0, 1.0);
    let a = (255.0 * vis) as u8;
    if a < 12 {
        return;
    }

    let cx = x0 + cu * sz;
    let cy = y0 + cv * sz;
    let loaded = matches!(site.mine_phase, MinePhase::Emerging)
        || (site.mine_phase == MinePhase::Unloading && site.mine_wait > 24);

    // Draw little miner walking right behind/pushing the cart (only once clear of portal darkness)
    if p > 0.14 {
        let mu = cu + 0.062;
        let mv = cv - 0.042;
        let pushing_out = site.mine_phase == MinePhase::Emerging;
        let walk_p = if matches!(site.mine_phase, MinePhase::Emerging | MinePhase::Returning) {
            p * 28.0
        } else {
            0.0
        };
        let arm_ang = if site.mine_phase == MinePhase::Unloading {
            -0.3 + (site.tick_acc * 0.28).sin() * 0.65
        } else {
            0.28
        };
        draw_tiny_worker(
            canvas,
            x0 + mu * sz,
            y0 + mv * sz,
            [86, 94, 108], // dusty slate-blue miner tunic
            [138, 98, 54], // leather miner cap
            !pushing_out,
            walk_p,
            arm_ang,
            if site.mine_phase == MinePhase::Unloading { 5.0 } else { 0.0 },
            Some([152, 158, 168]),
            clip,
        );
    }

    // Draw chunky 3D isometric wooden ore cart riding squarely on the rails!
    let ix = cx.round() as i32;
    let iy = cy.round() as i32;
    // Ground/rail cast shadow
    for dy in 0..=3 {
        for dx in -9..=10 {
            put_px(canvas, ix + dx + 2, iy + dy + 1, [16, 18, 22], (a as u16 * 42 / 100) as u8, clip);
        }
    }
    // Two iron-rimmed spoked wheels resting right on the track rails
    for wx in [-5i32, 4i32] {
        let wy = iy + (if wx < 0 { 2 } else { -1 });
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                if dx * dx + dy * dy <= 4 {
                    let c = if dx == 0 && dy == 0 {
                        [178, 174, 162]
                    } else if dx.abs() <= 1 && dy.abs() <= 1 {
                        [98, 72, 44]
                    } else {
                        [44, 40, 38]
                    };
                    put_px(canvas, ix + wx + dx, wy + dy, c, a, clip);
                }
            }
        }
    }
    // Trapezoidal wooden slat hopper body (flares slightly outward toward top rim, matched to 2:1 rail slope)
    for dy in 1..=10 {
        let half_w = 7 + dy / 5;
        for dx in -half_w..=half_w {
            let slope_y = -dx / 3;
            let py = iy - dy + slope_y;
            let border = dx.abs() == half_w || dy == 1 || dy == 10;
            let strap = dx == -3 || dx == 3;
            let wood = if border {
                [46, 30, 18]
            } else if strap {
                [64, 66, 72] // dark forged iron vertical brace straps
            } else if dy == 5 {
                [76, 52, 30] // horizontal plank seam
            } else if dx < 0 {
                [158, 112, 66] // sunlit front-left timber face
            } else {
                [112, 76, 44] // shaded side face
            };
            put_px(canvas, ix + dx, py, wood, a, clip);
        }
    }
    // Tall heaped mound of dark glittering iron ore chunks inside the cart when loaded!
    if loaded {
        for &(ox, oy, ore_c) in &[
            (-6, -10, [68, 74, 86]),
            (-4, -12, [96, 104, 118]),
            (-2, -13, [142, 150, 166]), // bright metallic glint!
            (0, -14, [78, 84, 96]),
            (2, -13, [126, 112, 96]),  // rust-iron vein highlight
            (4, -12, [88, 94, 108]),
            (6, -10, [60, 66, 76]),
            (-1, -11, [164, 174, 188]), // top iron specular
            (2, -11, [74, 80, 92]),
        ] {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    put_px(canvas, ix + ox + dx, iy + oy + dy, ore_c, a, clip);
                }
            }
        }
    }
}

fn draw_lumber_yard(
    canvas: &mut Canvas,
    site: &SiteAnim,
    x0: f32,
    y0: f32,
    sz: f32,
    clip: (i32, i32, i32, i32),
) {
    if !site.working {
        return;
    }

    // 1. Spinning gleaming circular saw teeth glint + sliding plank at (0.42, 0.63)
    let sx = (x0 + 0.42 * sz).round() as i32;
    let sy = (y0 + 0.63 * sz).round() as i32;
    let glint_a = (site.saw_t).cos();
    let glint_b = (site.saw_t).sin();
    let gx = (sx as f32 + glint_a * 4.5).round() as i32;
    let gy = (sy as f32 + glint_b * 4.5).round() as i32;
    put_px(canvas, gx, gy, [252, 252, 255], 230, clip);
    put_px(canvas, gx + 1, gy, [224, 232, 240], 170, clip);

    // 2. Animated crane hoist rope & real chunky cylindrical timber log aligned with jib (u = 0.892)
    let jib_x = x0 + 0.892 * sz;
    let jib_y = y0 + 0.275 * sz;
    let hook_y = y0 + (0.61 - site.crane_pos * 0.20) * sz;
    draw_line(canvas, jib_x, jib_y, jib_x, hook_y, [148, 122, 86], 235, false, clip);
    // Chunky cylindrical cut timber log swinging gently in iron rope sling!
    let sway = (site.tick_acc * 0.08).sin() * 1.4;
    let lx = (jib_x + sway).round() as i32;
    let ly = (hook_y + 3.0).round() as i32;
    for dx in -9i32..=9 {
        let slope_y = -dx / 3;
        for dy in -2i32..=3 {
            let py = ly + dy + slope_y;
            let c = if dx == -9 {
                [214, 178, 124] // pale cut log end face
            } else if dy == -2 || dy == 3 {
                [58, 36, 18] // dark timber outline
            } else if dx.abs() <= 1 {
                [88, 76, 58] // hoist rope sling wrapped around center
            } else if dy == -1 {
                [188, 134, 74] // sunlit top bark
            } else if dy == 0 || dy == 1 {
                [152, 102, 52] // mid bark
            } else {
                [106, 68, 34] // shaded underside
            };
            put_px(canvas, lx + dx, py, c, 255, clip);
        }
    }

    // 3. Little sawyer leaning beside the sawmill bench sliding a golden plank across the saw
    let feed = (site.tick_acc * 0.09).sin() * 0.018;
    let plx = x0 + (0.37 + feed) * sz;
    let ply = y0 + 0.655 * sz;
    draw_line(canvas, plx - 4.0, ply + 1.0, plx + 8.0, ply - 3.0, [212, 166, 98], 245, true, clip);
    draw_tiny_worker(
        canvas,
        x0 + (0.31 + feed) * sz,
        y0 + 0.695 * sz,
        [88, 114, 62], // forest-green woodsman tunic
        [108, 76, 46], // brown cap
        true,
        0.0,
        -0.12 + (site.tick_acc * 0.14).sin() * 0.25,
        0.0,
        None,
        clip,
    );

    // 4. Little woodcutter on the sunlit front-left dirt clearing chopping a log on a chopping stump!
    let stx = (x0 + 0.285 * sz).round() as i32;
    let sty = (y0 + 0.845 * sz).round() as i32;
    for dy in -3..=1 {
        for dx in -3..=3 {
            let c = if dy == -3 { [204, 168, 114] } else if dx < 0 { [134, 92, 52] } else { [94, 62, 34] };
            put_px(canvas, stx + dx, sty + dy, c, 245, clip);
        }
    }
    let axe_ang = if site.chop_t < 0.52 {
        -0.2 - (site.chop_t / 0.52) * 1.25
    } else if site.chop_t < 0.68 {
        -1.45 + ((site.chop_t - 0.52) / 0.16) * 1.95
    } else {
        0.50 - ((site.chop_t - 0.68) / 0.32) * 0.70
    };
    draw_tiny_worker(
        canvas,
        x0 + 0.22 * sz,
        y0 + 0.85 * sz,
        [142, 86, 48], // warm russet lumberjack tunic
        [68, 50, 32],
        true,
        0.0,
        axe_ang,
        6.0,
        Some([192, 200, 210]),
        clip,
    );
}

fn draw_quarry(
    canvas: &mut Canvas,
    site: &SiteAnim,
    x0: f32,
    y0: f32,
    sz: f32,
    clip: (i32, i32, i32, i32),
) {
    if !site.working {
        return;
    }
    // Crane boom tip (0.32, 0.50) winching a freshly cut pale limestone block up from the deep pit!
    let top_x = x0 + 0.320 * sz;
    let top_y = y0 + 0.500 * sz;
    let block_y = y0 + (0.71 - site.quarry_pos * 0.14) * sz;
    draw_line(canvas, top_x, top_y, top_x, block_y, [136, 114, 82], 225, false, clip);
    // Cut limestone block hanging in dark rope sling when winching up
    if site.quarry_dir > 0.0 || site.quarry_wait > 20 {
        let bx = top_x.round() as i32;
        let by = block_y.round() as i32;
        for dy in 0i32..6 {
            for dx in -4i32..=4 {
                let c = if dx.abs() == 4 || dy == 5 {
                    [78, 70, 56]
                } else if dx == 0 {
                    [118, 96, 66] // rope sling strap
                } else if dy == 0 {
                    [240, 228, 200]
                } else if dx < 0 {
                    [216, 200, 170]
                } else {
                    [168, 152, 126]
                };
                put_px(canvas, bx + dx, by + dy, c, 255, clip);
            }
        }
    }
    // Tiny quarryman standing right beside the timber winch crank on the rim
    let crank = (site.tick_acc * 0.14).sin() * 0.50;
    draw_tiny_worker(
        canvas,
        x0 + 0.248 * sz,
        y0 + 0.535 * sz,
        [142, 134, 118], // stone-dusted tunic
        [94, 78, 58],
        true,
        0.0,
        crank,
        0.0,
        None,
        clip,
    );
}
