//! Draws a map: one 32x32-pixel texture per chunk, one pixel per tile in
//! its terrain's color, scaled up to the tile size. The map is either local
//! (the sim, generated here and stepped by the tick clock) or a world
//! server's, followed through a [`NetClient`]; then only changed chunks
//! are redrawn. Colonists are drawn by GDScript from
//! [`MapView::colonists`].

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use godot::classes::canvas_item::TextureFilter;
use godot::classes::image::Format;
use godot::classes::{INode2D, Image, ImageTexture, Node2D, Sprite2D};
use godot::prelude::*;
use wyrmwire_protocol::{Tile, WireCommand, WireTool};
use wyrmwire_sim::data::Defs;
use wyrmwire_sim::item::Stack;
use wyrmwire_sim::map::{CHUNK_SIZE, Chunk, ChunkPos, TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, ColonistView, Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::orders;
use wyrmwire_sim::plant::PlantId;
use wyrmwire_sim::speed::{GameSpeed, TickClock};
use wyrmwire_sim::terrain::TerrainId;
use wyrmwire_sim::work::{MAX_PRIORITY, MarkTool, WorkType, work_needed};

use crate::net_client::NetClient;

/// A tile's size on screen at 1x zoom, in pixels.
pub const TILE_PIXELS: f32 = 32.0;

/// Largest map side the view will generate.
const MAX_SIDE: i64 = 2_000;

/// Most slots [`MapView::line_slots`] gives.
const MAX_LINE: i64 = 1_000;

/// Starting colonists in the dev view.
const STARTING_COLONISTS: usize = 3;

/// Most ticks run in one frame, so a slow frame can't snowball.
const MAX_TICKS_PER_FRAME: u64 = 10;

/// Speeds as numbers for GDScript: 0 paused, 1 to 3 for 1x to 3x.
pub fn speed_from_number(n: i64) -> Option<GameSpeed> {
    match n {
        0 => Some(GameSpeed::Paused),
        1 => Some(GameSpeed::Normal),
        2 => Some(GameSpeed::Fast),
        3 => Some(GameSpeed::Faster),
        _ => None,
    }
}

pub fn speed_number(speed: GameSpeed) -> i64 {
    i64::from(speed.multiplier())
}

/// Where to draw a colonist, in tiles: part way into its current step.
pub fn draw_position(colonist: &ColonistView) -> (f32, f32) {
    let (x, y) = (colonist.pos.x as f32, colonist.pos.y as f32);
    match colonist.path.first() {
        Some(next) if colonist.step_need > 0 => {
            let t = (colonist.progress as f32 / colonist.step_need as f32).min(1.0);
            (x + (next.x as f32 - x) * t, y + (next.y as f32 - y) * t)
        }
        _ => (x, y),
    }
}

/// A chunk's tiles as RGB bytes, row by row: a plant's color where there
/// is one, otherwise the terrain's.
pub fn chunk_rgb(chunk: &Chunk, defs: &Defs) -> Vec<u8> {
    chunk
        .tiles()
        .iter()
        .zip(chunk.plants())
        .flat_map(|(&terrain, plant)| {
            let color = match plant {
                Some(plant) => defs.plants.get(*plant).color,
                None => defs.terrain.get(terrain).color,
            };
            [color.0, color.1, color.2]
        })
        .collect()
}

/// The stacks of items on the tiles from `from` to `to` (both included),
/// row by row. Tiles off the map are skipped.
pub fn stacks_in(map: &TileMap, from: TilePos, to: TilePos) -> Vec<(TilePos, Stack)> {
    let x0 = from.x.max(0);
    let y0 = from.y.max(0);
    let x1 = to.x.min(map.width() as i32 - 1);
    let y1 = to.y.min(map.height() as i32 - 1);
    let mut found = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let pos = TilePos::new(x, y);
            if let Some(stack) = map.stack(pos) {
                found.push((pos, stack));
            }
        }
    }
    found
}

/// Sides of a stockpile tile with no stockpile beside them, as bits.
pub const EDGE_UP: u8 = 1;
pub const EDGE_RIGHT: u8 = 2;
pub const EDGE_DOWN: u8 = 4;
pub const EDGE_LEFT: u8 = 8;

/// The stockpile tiles from `from` to `to` (both included), row by row,
/// each with its edges: the sides with no stockpile beside them.
pub fn zones_in(map: &TileMap, from: TilePos, to: TilePos) -> Vec<(TilePos, u8)> {
    let x0 = from.x.max(0);
    let y0 = from.y.max(0);
    let x1 = to.x.min(map.width() as i32 - 1);
    let y1 = to.y.min(map.height() as i32 - 1);
    let mut found = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            if !map.zoned(TilePos::new(x, y)) {
                continue;
            }
            let mut edges = 0;
            for (dx, dy, edge) in [
                (0, -1, EDGE_UP),
                (1, 0, EDGE_RIGHT),
                (0, 1, EDGE_DOWN),
                (-1, 0, EDGE_LEFT),
            ] {
                if !map.zoned(TilePos::new(x + dx, y + dy)) {
                    edges |= edge;
                }
            }
            found.push((TilePos::new(x, y), edges));
        }
    }
    found
}

/// A work type's name, as the work tab shows it.
pub fn work_name(work: WorkType) -> &'static str {
    match work {
        WorkType::Mining => "Mining",
        WorkType::Chopping => "Chopping",
        WorkType::Hauling => "Hauling",
    }
}

/// A marked tile as drawn: its work type and how much of the work is
/// done, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownMark {
    pub pos: TilePos,
    pub work: WorkType,
    pub done: f32,
}

/// The marks on the tiles from `from` to `to` (both included), row by
/// row, with the share of their work done.
pub fn marks_in(
    map: &TileMap,
    defs: &Defs,
    progress: &BTreeMap<TilePos, u32>,
    from: TilePos,
    to: TilePos,
) -> Vec<ShownMark> {
    map.marks_in(from, to)
        .map(|(pos, mark)| {
            let done = progress.get(&pos).copied().unwrap_or(0);
            let share = match work_needed(map, defs, mark, pos) {
                Some(need) if need > 0 => (done as f32 / need as f32).min(1.0),
                _ => 0.0,
            };
            ShownMark {
                pos,
                work: mark.work(),
                done: share,
            }
        })
        .collect()
}

/// How many of a chunk's tiles are on the map, across and down.
fn visible_tiles(map: &TileMap, pos: ChunkPos) -> (u32, u32) {
    let wide = (map.width() - pos.x * CHUNK_SIZE).min(CHUNK_SIZE);
    let high = (map.height() - pos.y * CHUNK_SIZE).min(CHUNK_SIZE);
    (wide, high)
}

/// Where the map comes from.
enum Source {
    /// Generated here and run by the clock.
    Local(Box<MapSim>),
    /// A world server's, through the network node.
    Online(Gd<NetClient>),
}

/// Draws a local or online map, one sprite per chunk.
#[derive(GodotClass)]
#[class(base = Node2D)]
pub struct MapView {
    base: Base<Node2D>,
    defs: Defs,
    generator: MapGenerator,
    source: Option<Source>,
    sprites: HashMap<ChunkPos, Gd<Sprite2D>>,
    clock: TickClock,
    seed: u64,
}

#[godot_api]
impl INode2D for MapView {
    fn init(base: Base<Node2D>) -> Self {
        let defs = Defs::builtin();
        let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .expect("built-in map generation rules match the built-in terrain");
        Self {
            base,
            defs,
            generator,
            source: None,
            sprites: HashMap::new(),
            clock: TickClock::new(GameSpeed::Normal),
            seed: 0,
        }
    }

    fn process(&mut self, delta: f64) {
        let ticks = self
            .clock
            .advance(Duration::from_secs_f64(delta.max(0.0)))
            .min(MAX_TICKS_PER_FRAME);
        match &mut self.source {
            Some(Source::Local(sim)) => sim.run(ticks),
            Some(Source::Online(_)) => self.redraw_online(),
            None => {}
        }
    }
}

#[godot_api]
impl MapView {
    /// Generates a map from a seed, with starting colonists, and draws it,
    /// replacing any old one.
    #[func]
    fn generate(&mut self, seed: i64, width: i64, height: i64) {
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            godot_error!("map size must be 1 to {MAX_SIDE} on each side, got {width}x{height}");
            return;
        }
        // Seeds are u64 in the sim; GDScript ints are i64. Same bits.
        let seed = seed as u64;
        let map = self
            .generator
            .generate(width as u32, height as u32, seed)
            .expect("size was checked");
        self.clear();
        self.seed = seed;
        for cy in 0..map.chunks_high() {
            for cx in 0..map.chunks_wide() {
                let pos = ChunkPos { x: cx, y: cy };
                let drawing = ChunkDrawing::of(&map, pos, &self.defs);
                self.draw(drawing);
            }
        }
        let mut sim = MapSim::new(map, self.defs.clone(), seed, 0);
        sim.spawn_starting_colonists(STARTING_COLONISTS);
        self.source = Some(Source::Local(Box::new(sim)));
    }

    /// Shows the world `net` is in, from now on, replacing any local map.
    /// Draws nothing while it isn't in one.
    #[func]
    fn follow(&mut self, net: Gd<NetClient>) {
        self.clear();
        self.source = Some(Source::Online(net));
        self.redraw_online();
    }

    /// Colonists, by id. Each is a dictionary: `id` (int), `name`,
    /// `tile` (Vector2i), `draw_tile` (Vector2, part way into a step),
    /// `path` (PackedVector2Array of tiles still to walk), `priorities`
    /// (PackedInt32Array, one per work type: 0 off, 1 to 4), its job:
    /// `job_work` (the work type's number, or -1 with no job) and
    /// `job_target` (Vector2i), and its load: `carry_count` (0 for none)
    /// and `carry_color` (the item's color).
    #[func]
    fn colonists(&self) -> Array<VarDictionary> {
        let mut list = Array::new();
        let colonists = self.read(|shown| shown.colonists.to_vec());
        for colonist in colonists.into_iter().flatten() {
            let (dx, dy) = draw_position(&colonist);
            let path: PackedVector2Array = colonist
                .path
                .iter()
                .map(|t| Vector2::new(t.x as f32, t.y as f32))
                .collect();
            let mut info = VarDictionary::new();
            info.set("id", i64::from(colonist.id.0));
            info.set("name", colonist.name.as_str());
            info.set("tile", Vector2i::new(colonist.pos.x, colonist.pos.y));
            info.set("draw_tile", Vector2::new(dx, dy));
            info.set("path", &path);
            let priorities: PackedInt32Array =
                colonist.priorities.iter().map(|&p| i32::from(p)).collect();
            info.set("priorities", &priorities);
            let (work, target) = match colonist.job {
                Some(job) => (job.work.index() as i64, job.target),
                None => (-1, colonist.pos),
            };
            info.set("job_work", work);
            info.set("job_target", Vector2i::new(target.x, target.y));
            let (count, color) = match colonist.carrying {
                Some(load) => {
                    let c = self.defs.items.get(load.item).color;
                    (load.count, Color::from_rgba8(c.0, c.1, c.2, 255))
                }
                None => (0, Color::TRANSPARENT_BLACK),
            };
            info.set("carry_count", i64::from(count));
            info.set("carry_color", color);
            list.push(&info);
        }
        list
    }

    /// Orders colonists to walk to a tile (or as close as they can get).
    /// Applied on the next tick (online, the server's next tick).
    #[func]
    fn order_move(&mut self, ids: PackedInt64Array, x: i64, y: i64) {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return;
        };
        let ids = ids
            .as_slice()
            .iter()
            .filter_map(|&id| u32::try_from(id).ok());
        match &mut self.source {
            Some(Source::Local(sim)) => {
                for id in ids {
                    sim.submit(Command::MoveTo {
                        colonist: ColonistId(id),
                        target: TilePos::new(x, y),
                    });
                }
            }
            Some(Source::Online(net)) => {
                let mut net = net.bind_mut();
                let Some(connection) = net.connection() else {
                    return;
                };
                for colonist in ids {
                    connection.send_command(WireCommand::MoveTo {
                        colonist,
                        target: Tile { x, y },
                    });
                }
            }
            None => {}
        }
    }

    /// Orders colonists to spread evenly along the line from `from` to
    /// `to`, one per tile, in order along it. Applied on the next tick.
    #[func]
    fn order_line(&mut self, ids: PackedInt64Array, from: Vector2i, to: Vector2i) {
        let mut colonists: Vec<u32> = Vec::new();
        for id in ids
            .as_slice()
            .iter()
            .filter_map(|&id| u32::try_from(id).ok())
        {
            if !colonists.contains(&id) {
                colonists.push(id);
            }
        }
        match &mut self.source {
            Some(Source::Local(sim)) => sim.submit(Command::MoveLine {
                colonists: colonists.into_iter().map(ColonistId).collect(),
                from: TilePos::new(from.x, from.y),
                to: TilePos::new(to.x, to.y),
            }),
            Some(Source::Online(net)) => {
                let mut net = net.bind_mut();
                if let Some(connection) = net.connection() {
                    connection.send_command(WireCommand::MoveLine {
                        colonists,
                        from: Tile {
                            x: from.x,
                            y: from.y,
                        },
                        to: Tile { x: to.x, y: to.y },
                    });
                }
            }
            None => {}
        }
    }

    /// Where `count` colonists ordered along the line from `from` to `to`
    /// will stand, for drawing the line before it's ordered. The sim moves
    /// a slot to the nearest free tile if it's blocked or taken.
    #[func]
    fn line_slots(&self, from: Vector2i, to: Vector2i, count: i64) -> Array<Vector2i> {
        let count = usize::try_from(count.clamp(0, MAX_LINE)).unwrap_or(0);
        orders::line_slots(
            TilePos::new(from.x, from.y),
            TilePos::new(to.x, to.y),
            count,
        )
        .into_iter()
        .map(|tile| Vector2i::new(tile.x, tile.y))
        .collect()
    }

    /// The stacks of items on the tiles from `from` to `to` (both
    /// included), for drawing: each has `tile`, `count`, `name`, and
    /// `color`.
    #[func]
    fn stacks_in(&self, from: Vector2i, to: Vector2i) -> Array<VarDictionary> {
        let from = TilePos::new(from.x, from.y);
        let to = TilePos::new(to.x, to.y);
        let stacks = self
            .read(|shown| stacks_in(shown.map, from, to))
            .unwrap_or_default();
        stacks
            .into_iter()
            .map(|(pos, stack)| {
                let def = self.defs.items.get(stack.item);
                let c = def.color;
                let mut info = VarDictionary::new();
                info.set("tile", Vector2i::new(pos.x, pos.y));
                info.set("count", i64::from(stack.count));
                info.set("name", def.name.as_str());
                info.set("color", Color::from_rgba8(c.0, c.1, c.2, 255));
                info
            })
            .collect()
    }

    /// The marks on the tiles from `from` to `to` (both included), for
    /// drawing: each has `tile`, `work` (the work type's number), and
    /// `done` (the share of the work done, 0 to 1).
    #[func]
    fn marks_in(&self, from: Vector2i, to: Vector2i) -> Array<VarDictionary> {
        let from = TilePos::new(from.x, from.y);
        let to = TilePos::new(to.x, to.y);
        let marks = self
            .read(|shown| marks_in(shown.map, &self.defs, shown.progress, from, to))
            .unwrap_or_default();
        marks
            .into_iter()
            .map(|mark| {
                let mut info = VarDictionary::new();
                info.set("tile", Vector2i::new(mark.pos.x, mark.pos.y));
                info.set("work", mark.work.index() as i64);
                info.set("done", mark.done);
                info
            })
            .collect()
    }

    /// The stockpile tiles from `from` to `to` (both included), for
    /// drawing: each has `tile` and `edges`, the sides with no stockpile
    /// beside them (bits: 1 up, 2 right, 4 down, 8 left).
    #[func]
    fn zones_in(&self, from: Vector2i, to: Vector2i) -> Array<VarDictionary> {
        let from = TilePos::new(from.x, from.y);
        let to = TilePos::new(to.x, to.y);
        let zones = self
            .read(|shown| zones_in(shown.map, from, to))
            .unwrap_or_default();
        zones
            .into_iter()
            .map(|(pos, edges)| {
                let mut info = VarDictionary::new();
                info.set("tile", Vector2i::new(pos.x, pos.y));
                info.set("edges", i64::from(edges));
                info
            })
            .collect()
    }

    /// Adds the tiles from `from` to `to` (both included) to stockpiles,
    /// or with `add` false, takes them out. Stockpiles only go on dry
    /// tiles colonists can walk on.
    #[func]
    fn zone(&mut self, from: Vector2i, to: Vector2i, add: bool) {
        self.command(
            Command::Zone {
                from: TilePos::new(from.x, from.y),
                to: TilePos::new(to.x, to.y),
                add,
            },
            WireCommand::Zone {
                from: Tile {
                    x: from.x,
                    y: from.y,
                },
                to: Tile { x: to.x, y: to.y },
                add,
            },
        );
    }

    /// Marks the tiles from `from` to `to` (both included) for work: tool
    /// 0 mines, 1 chops, 2 cancels, 3 hauls. Marks only go on what they
    /// fit.
    #[func]
    fn mark(&mut self, from: Vector2i, to: Vector2i, tool: i64) {
        let (local, wire) = match tool {
            0 => (MarkTool::Mine, WireTool::Mine),
            1 => (MarkTool::Chop, WireTool::Chop),
            2 => (MarkTool::Cancel, WireTool::Cancel),
            3 => (MarkTool::Haul, WireTool::Haul),
            _ => {
                godot_error!("tool must be 0 to 3, got {tool}");
                return;
            }
        };
        self.command(
            Command::Mark {
                from: TilePos::new(from.x, from.y),
                to: TilePos::new(to.x, to.y),
                tool: local,
            },
            WireCommand::Mark {
                from: Tile {
                    x: from.x,
                    y: from.y,
                },
                to: Tile { x: to.x, y: to.y },
                tool: wire,
            },
        );
    }

    /// The work types' names, in their fixed order (their numbers).
    #[func]
    fn work_types(&self) -> PackedStringArray {
        WorkType::ALL
            .iter()
            .map(|&work| GString::from(work_name(work)))
            .collect()
    }

    /// Sets a colonist's priority for a work type: 0 off, 1 (first) to 4.
    #[func]
    fn set_priority(&mut self, colonist: i64, work: i64, priority: i64) {
        let work = usize::try_from(work).ok().and_then(WorkType::from_index);
        let (Ok(colonist), Some(work), Ok(priority)) =
            (u32::try_from(colonist), work, u8::try_from(priority))
        else {
            godot_error!("no work type {work:?} or bad colonist or priority");
            return;
        };
        if priority > MAX_PRIORITY {
            godot_error!("priority must be 0 to {MAX_PRIORITY}, got {priority}");
            return;
        }
        self.command(
            Command::SetPriority {
                colonist: ColonistId(colonist),
                work,
                priority,
            },
            WireCommand::SetPriority {
                colonist,
                work: work.index() as u8,
                priority,
            },
        );
    }

    /// Switches between numbered priorities and checkboxes.
    #[func]
    fn set_numbered_priorities(&mut self, numbered: bool) {
        self.command(
            Command::SetNumberedPriorities(numbered),
            WireCommand::SetNumberedPriorities { numbered },
        );
    }

    /// Whether priorities are numbers rather than checkboxes.
    #[func]
    fn numbered_priorities(&self) -> bool {
        self.read(|shown| shown.numbered).unwrap_or(false)
    }

    /// Drops items at a tile and the nearest ones with room, by item id
    /// (such as "stone"). Returns whether they all fit (if not, none are
    /// dropped). For tests and the sandbox; local maps only.
    #[func]
    fn drop_items(&mut self, x: i64, y: i64, item: GString, count: i64) -> bool {
        let (Ok(x), Ok(y), Ok(count)) = (i32::try_from(x), i32::try_from(y), u32::try_from(count))
        else {
            return false;
        };
        let Some(item) = self.defs.items.id_of(&item.to_string()) else {
            return false;
        };
        match &mut self.source {
            Some(Source::Local(sim)) => sim.drop_items(TilePos::new(x, y), item, count).is_ok(),
            _ => false,
        }
    }

    /// Runs ticks right away, regardless of speed. For tests; local maps
    /// only.
    #[func]
    fn run_ticks(&mut self, ticks: i64) {
        if let Some(Source::Local(sim)) = &mut self.source {
            sim.run(u64::try_from(ticks).unwrap_or(0));
        }
    }

    /// Sets the speed: 0 paused, 1 to 3 for 1x to 3x.
    #[func]
    fn set_speed(&mut self, speed: i64) {
        match speed_from_number(speed) {
            Some(speed) => self.clock.set_speed(speed),
            None => godot_error!("speed must be 0 to 3, got {speed}"),
        }
    }

    #[func]
    fn speed(&self) -> i64 {
        speed_number(self.clock.speed())
    }

    /// Ticks run on the current map.
    #[func]
    fn tick(&self) -> i64 {
        self.read(|shown| shown.tick as i64).unwrap_or(0)
    }

    /// The seed of the current local map.
    #[func]
    fn map_seed(&self) -> i64 {
        self.seed as i64
    }

    /// The current map's size on screen at 1x zoom, in pixels.
    #[func]
    fn map_pixel_size(&self) -> Vector2 {
        self.read(|shown| {
            Vector2::new(shown.map.width() as f32, shown.map.height() as f32) * TILE_PIXELS
        })
        .unwrap_or(Vector2::ZERO)
    }

    /// The color a tile is drawn in (its plant's, or its terrain's), or
    /// transparent off the map.
    #[func]
    fn tile_color_at(&self, x: i64, y: i64) -> Color {
        let Some((terrain, plant)) = self.tile_at(x, y) else {
            return Color::from_rgba(0.0, 0.0, 0.0, 0.0);
        };
        let c = match plant {
            Some(plant) => self.defs.plants.get(plant).color,
            None => self.defs.terrain.get(terrain).color,
        };
        Color::from_rgba8(c.0, c.1, c.2, 255)
    }

    /// What's at a tile, such as "Grass" or "Grass, Tree", or an empty
    /// string off the map.
    #[func]
    fn tile_name_at(&self, x: i64, y: i64) -> GString {
        let Some((terrain, plant)) = self.tile_at(x, y) else {
            return GString::new();
        };
        let ground = &self.defs.terrain.get(terrain).name;
        let text = match plant {
            Some(plant) => format!("{ground}, {}", self.defs.plants.get(plant).name),
            None => ground.clone(),
        };
        GString::from(text.as_str())
    }
}

impl MapView {
    /// Reads the current map's state, if there is a map.
    fn read<R>(&self, f: impl FnOnce(&Shown) -> R) -> Option<R> {
        match self.source.as_ref()? {
            Source::Local(sim) => {
                let colonists = sim.colonists();
                Some(f(&Shown {
                    map: sim.map(),
                    colonists: &colonists,
                    tick: sim.tick(),
                    progress: sim.work_progress(),
                    numbered: sim.numbered_priorities(),
                }))
            }
            Source::Online(net) => {
                let mut net = net.clone();
                let mut net = net.bind_mut();
                let world = net.connection()?.world()?;
                Some(f(&Shown {
                    map: world.map(),
                    colonists: world.colonists(),
                    tick: world.tick(),
                    progress: world.work_progress(),
                    numbered: world.numbered_priorities(),
                }))
            }
        }
    }

    /// Gives a command to the local sim, or sends it to the server.
    fn command(&mut self, local: Command, wire: WireCommand) {
        match &mut self.source {
            Some(Source::Local(sim)) => sim.submit(local),
            Some(Source::Online(net)) => {
                let mut net = net.bind_mut();
                if let Some(connection) = net.connection() {
                    connection.send_command(wire);
                }
            }
            None => {}
        }
    }

    /// The terrain at a tile, or `None` off the map (or with no map).
    /// A tile's terrain and plant, or `None` off the map.
    fn tile_at(&self, x: i64, y: i64) -> Option<(TerrainId, Option<PlantId>)> {
        let tile = TilePos::new(i32::try_from(x).ok()?, i32::try_from(y).ok()?);
        self.read(|shown| Some((shown.map.terrain(tile)?, shown.map.plant(tile))))
            .flatten()
    }

    /// Redraws the chunks of the followed world that changed, or clears
    /// the drawing when it's not in a world.
    fn redraw_online(&mut self) {
        let Some(Source::Online(net)) = &self.source else {
            return;
        };
        let mut net = net.clone();
        let drawings = {
            let mut net = net.bind_mut();
            net.connection().and_then(|c| c.world_mut()).map(|world| {
                world
                    .take_changed()
                    .into_iter()
                    .map(|pos| ChunkDrawing::of(world.map(), pos, &self.defs))
                    .collect::<Vec<_>>()
            })
        };
        match drawings {
            Some(drawings) => drawings.into_iter().for_each(|d| self.draw(d)),
            None => self.clear_sprites(),
        }
    }

    /// Removes the old map's sprites right away, and the map.
    fn clear(&mut self) {
        self.clear_sprites();
        self.source = None;
    }

    fn clear_sprites(&mut self) {
        for (_, sprite) in self.sprites.drain() {
            sprite.free();
        }
    }

    /// Shows a chunk, in a new sprite or the one already showing it.
    fn draw(&mut self, drawing: ChunkDrawing) {
        let bytes = PackedByteArray::from(drawing.rgb.as_slice());
        let side = CHUNK_SIZE as i32;
        let image = Image::create_from_data(side, side, false, Format::RGB8, &bytes)
            .expect("chunk image data has the right size");
        let texture = ImageTexture::create_from_image(&image).expect("image is valid");
        if let Some(sprite) = self.sprites.get_mut(&drawing.pos) {
            sprite.set_texture(&texture);
            return;
        }
        let pos = drawing.pos;
        let mut sprite = Sprite2D::new_alloc();
        sprite.set_texture(&texture);
        sprite.set_centered(false);
        sprite.set_texture_filter(TextureFilter::NEAREST);
        sprite.set_scale(Vector2::splat(TILE_PIXELS));
        // Chunks on the right and bottom edges stick out past the map;
        // show only the tiles on it.
        let (tiles_wide, tiles_high) = drawing.visible;
        sprite.set_region_enabled(true);
        sprite.set_region_rect(Rect2::new(
            Vector2::ZERO,
            Vector2::new(tiles_wide as f32, tiles_high as f32),
        ));
        let chunk_pixels = CHUNK_SIZE as f32 * TILE_PIXELS;
        sprite.set_position(Vector2::new(
            pos.x as f32 * chunk_pixels,
            pos.y as f32 * chunk_pixels,
        ));
        self.base_mut().add_child(&sprite);
        self.sprites.insert(pos, sprite);
    }
}

/// One map's state, local or online, for reading.
struct Shown<'a> {
    map: &'a TileMap,
    colonists: &'a [ColonistView],
    tick: u64,
    progress: &'a BTreeMap<TilePos, u32>,
    numbered: bool,
}

/// What a chunk's sprite shows.
struct ChunkDrawing {
    pos: ChunkPos,
    rgb: Vec<u8>,
    /// Tiles on the map, across and down.
    visible: (u32, u32),
}

impl ChunkDrawing {
    fn of(map: &TileMap, pos: ChunkPos, defs: &Defs) -> Self {
        let chunk = map.chunk(pos).expect("chunk is on the map");
        Self {
            pos,
            rgb: chunk_rgb(chunk, defs),
            visible: visible_tiles(map, pos),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_pixels_use_terrain_colors() {
        let defs = Defs::builtin();
        let grass = defs.terrain.id_of("grass").unwrap();
        let rock = defs.terrain.id_of("rock").unwrap();
        let mut map = TileMap::new(40, 40, grass).unwrap();
        map.set_terrain(TilePos::new(33, 34), rock);

        let pixels = chunk_rgb(map.chunk(ChunkPos { x: 1, y: 1 }).unwrap(), &defs);
        assert_eq!(pixels.len(), (CHUNK_SIZE * CHUNK_SIZE * 3) as usize);
        let at = |x: usize, y: usize| {
            let i = (y * CHUNK_SIZE as usize + x) * 3;
            (pixels[i], pixels[i + 1], pixels[i + 2])
        };
        let color = |id| {
            let c = defs.terrain.get(id).color;
            (c.0, c.1, c.2)
        };
        assert_eq!(at(1, 2), color(rock));
        assert_eq!(at(0, 0), color(grass));
    }

    #[test]
    fn stacks_are_listed_for_a_rectangle_of_tiles() {
        let defs = Defs::builtin();
        let stone = defs.items.id_of("stone").unwrap();
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        let stack = |count| Stack { item: stone, count };
        map.set_stack(TilePos::new(2, 2), Some(stack(5)));
        map.set_stack(TilePos::new(39, 39), Some(stack(6)));
        map.set_stack(TilePos::new(10, 2), Some(stack(7)));
        assert_eq!(
            stacks_in(&map, TilePos::new(-5, 0), TilePos::new(9, 50)),
            [(TilePos::new(2, 2), stack(5))]
        );
        assert_eq!(
            stacks_in(&map, TilePos::new(0, 0), TilePos::new(100, 100)).len(),
            3
        );
        assert!(stacks_in(&map, TilePos::new(9, 9), TilePos::new(1, 1)).is_empty());
    }

    #[test]
    fn stockpiles_are_listed_with_their_edges() {
        let mut map = TileMap::new(40, 40, TerrainId(0)).unwrap();
        for (x, y) in [(0, 0), (1, 0), (1, 1), (5, 5)] {
            map.set_zoned(TilePos::new(x, y), true);
        }
        assert_eq!(
            zones_in(&map, TilePos::new(-3, -3), TilePos::new(3, 3)),
            [
                (TilePos::new(0, 0), EDGE_UP | EDGE_DOWN | EDGE_LEFT),
                (TilePos::new(1, 0), EDGE_UP | EDGE_RIGHT),
                (TilePos::new(1, 1), EDGE_RIGHT | EDGE_DOWN | EDGE_LEFT),
            ]
        );
        assert_eq!(
            zones_in(&map, TilePos::new(5, 5), TilePos::new(50, 50)),
            [(TilePos::new(5, 5), 15)]
        );
    }

    #[test]
    fn trees_are_drawn_over_the_ground() {
        let defs = Defs::builtin();
        let grass = defs.terrain.id_of("grass").unwrap();
        let tree = defs.plants.id_of("tree").unwrap();
        let mut map = TileMap::new(40, 40, grass).unwrap();
        map.set_plant(TilePos::new(2, 3), Some(tree));
        let pixels = chunk_rgb(map.chunk(ChunkPos { x: 0, y: 0 }).unwrap(), &defs);
        let i = (3 * CHUNK_SIZE as usize + 2) * 3;
        let c = defs.plants.get(tree).color;
        assert_eq!((pixels[i], pixels[i + 1], pixels[i + 2]), (c.0, c.1, c.2));
    }

    #[test]
    fn speeds_are_numbered_0_to_3() {
        use wyrmwire_sim::speed::GameSpeed;
        for (n, speed) in [
            (0, GameSpeed::Paused),
            (1, GameSpeed::Normal),
            (2, GameSpeed::Fast),
            (3, GameSpeed::Faster),
        ] {
            assert_eq!(speed_from_number(n), Some(speed));
            assert_eq!(speed_number(speed), n);
        }
        assert_eq!(speed_from_number(4), None);
        assert_eq!(speed_from_number(-1), None);
    }

    #[test]
    fn colonists_are_drawn_part_way_into_a_step() {
        use wyrmwire_sim::map_sim::{ColonistId, ColonistView};
        let mut view = ColonistView {
            id: ColonistId(0),
            name: "Ash".to_owned(),
            pos: TilePos::new(2, 3),
            path: vec![TilePos::new(3, 4)],
            searching: false,
            progress: 25,
            step_need: 100,
            priorities: [3; wyrmwire_sim::work::WORK_TYPES],
            job: None,
            carrying: None,
        };
        assert_eq!(draw_position(&view), (2.25, 3.25));
        view.path.clear();
        view.progress = 0;
        view.step_need = 0;
        assert_eq!(draw_position(&view), (2.0, 3.0));
    }

    #[test]
    fn marks_are_shown_with_the_share_of_work_done() {
        use wyrmwire_sim::work::Mark;
        let defs = Defs::builtin();
        let mut map = TileMap::new(40, 40, defs.terrain.id_of("soil").unwrap()).unwrap();
        let wall = TilePos::new(3, 3);
        map.set_terrain(wall, defs.terrain.id_of("rock_wall").unwrap());
        map.set_mark(wall, Some(Mark::Mine));
        let tree = TilePos::new(5, 4);
        map.set_plant(tree, defs.plants.id_of("tree"));
        map.set_mark(tree, Some(Mark::Chop));
        let need = work_needed(&map, &defs, Mark::Mine, wall).unwrap();
        let progress = BTreeMap::from([(wall, need / 4)]);
        let shown = marks_in(
            &map,
            &defs,
            &progress,
            TilePos::new(0, 0),
            TilePos::new(9, 9),
        );
        assert_eq!(
            shown,
            [
                ShownMark {
                    pos: wall,
                    work: WorkType::Mining,
                    done: 0.25
                },
                ShownMark {
                    pos: tree,
                    work: WorkType::Chopping,
                    done: 0.0
                },
            ]
        );
        assert!(
            marks_in(
                &map,
                &defs,
                &progress,
                TilePos::new(4, 4),
                TilePos::new(4, 9)
            )
            .is_empty()
        );
    }

    #[test]
    fn work_types_have_names_in_order() {
        let names: Vec<&str> = WorkType::ALL.into_iter().map(work_name).collect();
        assert_eq!(names, ["Mining", "Chopping", "Hauling"]);
    }

    #[test]
    fn tiles_are_32_pixels_on_screen() {
        assert_eq!(TILE_PIXELS, 32.0);
    }
}
