//! Runs and draws a local map: the sim, stepped by the tick clock, and one
//! 32x32-pixel texture per chunk, one pixel per tile in its terrain's
//! color, scaled up to the tile size. Colonists are drawn by GDScript from
//! [`MapView::colonists`].

use std::time::Duration;

use godot::classes::canvas_item::TextureFilter;
use godot::classes::image::Format;
use godot::classes::{INode2D, Image, ImageTexture, Node2D, Sprite2D};
use godot::prelude::*;
use wyrmwire_sim::map::{CHUNK_SIZE, Chunk, ChunkPos, TileMap, TilePos};
use wyrmwire_sim::map_sim::{ColonistId, ColonistView, Command, MapSim};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::speed::{GameSpeed, TickClock};
use wyrmwire_sim::terrain::{TerrainDefs, TerrainId};

/// A tile's size on screen at 1x zoom, in pixels.
pub const TILE_PIXELS: f32 = 32.0;

/// Largest map side the view will generate.
const MAX_SIDE: i64 = 2_000;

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

/// A chunk's tiles as RGB bytes, row by row, in their terrain's colors.
pub fn chunk_rgb(chunk: &Chunk, defs: &TerrainDefs) -> Vec<u8> {
    chunk
        .tiles()
        .iter()
        .flat_map(|&terrain| {
            let color = defs.get(terrain).color;
            [color.0, color.1, color.2]
        })
        .collect()
}

/// How many of a chunk's tiles are on the map, across and down.
fn visible_tiles(map: &TileMap, pos: ChunkPos) -> (u32, u32) {
    let wide = (map.width() - pos.x * CHUNK_SIZE).min(CHUNK_SIZE);
    let high = (map.height() - pos.y * CHUNK_SIZE).min(CHUNK_SIZE);
    (wide, high)
}

/// Generates a local map, runs it, and draws it, one sprite per chunk.
#[derive(GodotClass)]
#[class(base = Node2D)]
pub struct MapView {
    base: Base<Node2D>,
    defs: TerrainDefs,
    generator: MapGenerator,
    sim: Option<MapSim>,
    clock: TickClock,
    seed: u64,
}

#[godot_api]
impl INode2D for MapView {
    fn init(base: Base<Node2D>) -> Self {
        let defs = TerrainDefs::builtin();
        let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs)
            .expect("built-in map generation rules match the built-in terrain");
        Self {
            base,
            defs,
            generator,
            sim: None,
            clock: TickClock::new(GameSpeed::Normal),
            seed: 0,
        }
    }

    fn process(&mut self, delta: f64) {
        let ticks = self
            .clock
            .advance(Duration::from_secs_f64(delta.max(0.0)))
            .min(MAX_TICKS_PER_FRAME);
        if let Some(sim) = &mut self.sim {
            sim.run(ticks);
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
                let chunk = map.chunk(pos).expect("chunk is on the map");
                let sprite = self.chunk_sprite(&map, pos, chunk);
                self.base_mut().add_child(&sprite);
            }
        }
        let mut sim = MapSim::new(map, self.defs.clone(), seed, 0);
        sim.spawn_starting_colonists(STARTING_COLONISTS);
        self.sim = Some(sim);
    }

    /// Colonists, by id. Each is a dictionary: `id` (int), `name`,
    /// `tile` (Vector2i), `draw_tile` (Vector2, part way into a step), and
    /// `path` (PackedVector2Array of tiles still to walk).
    #[func]
    fn colonists(&self) -> Array<VarDictionary> {
        let mut list = Array::new();
        for colonist in self.sim.iter().flat_map(MapSim::colonists) {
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
            list.push(&info);
        }
        list
    }

    /// Orders colonists to walk to a tile (or as close as they can get).
    /// Applied on the next tick.
    #[func]
    fn order_move(&mut self, ids: PackedInt64Array, x: i64, y: i64) {
        let (Some(sim), Ok(x), Ok(y)) = (&mut self.sim, i32::try_from(x), i32::try_from(y)) else {
            return;
        };
        for &id in ids.as_slice() {
            let Ok(id) = u32::try_from(id) else { continue };
            sim.submit(Command::MoveTo {
                colonist: ColonistId(id),
                target: TilePos::new(x, y),
            });
        }
    }

    /// Runs ticks right away, regardless of speed. For tests.
    #[func]
    fn run_ticks(&mut self, ticks: i64) {
        if let Some(sim) = &mut self.sim {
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
        self.sim.as_ref().map_or(0, |sim| sim.tick() as i64)
    }

    /// The seed of the current map.
    #[func]
    fn map_seed(&self) -> i64 {
        self.seed as i64
    }

    /// The current map's size on screen at 1x zoom, in pixels.
    #[func]
    fn map_pixel_size(&self) -> Vector2 {
        self.sim
            .as_ref()
            .map(MapSim::map)
            .map_or(Vector2::ZERO, |map| {
                Vector2::new(map.width() as f32, map.height() as f32) * TILE_PIXELS
            })
    }

    /// The color a tile is drawn in, or transparent off the map.
    #[func]
    fn terrain_color_at(&self, x: i64, y: i64) -> Color {
        let terrain = self.terrain_at(x, y);
        terrain.map_or(Color::from_rgba(0.0, 0.0, 0.0, 0.0), |terrain| {
            let c = self.defs.get(terrain).color;
            Color::from_rgba8(c.0, c.1, c.2, 255)
        })
    }

    /// The terrain's name at a tile, or an empty string off the map.
    #[func]
    fn terrain_name_at(&self, x: i64, y: i64) -> GString {
        let terrain = self.terrain_at(x, y);
        terrain.map_or_else(GString::new, |terrain| {
            GString::from(self.defs.get(terrain).name.as_str())
        })
    }
}

impl MapView {
    /// The terrain at a tile, or `None` off the map (or with no map).
    fn terrain_at(&self, x: i64, y: i64) -> Option<TerrainId> {
        let map = self.sim.as_ref()?.map();
        map.terrain(TilePos::new(i32::try_from(x).ok()?, i32::try_from(y).ok()?))
    }

    /// Removes the old map's sprites right away.
    fn clear(&mut self) {
        let children = self.base().get_children();
        for child in children.iter_shared() {
            self.base_mut().remove_child(&child);
            child.free();
        }
        self.sim = None;
    }

    fn chunk_sprite(&self, map: &TileMap, pos: ChunkPos, chunk: &Chunk) -> Gd<Sprite2D> {
        let bytes = PackedByteArray::from(chunk_rgb(chunk, &self.defs).as_slice());
        let side = CHUNK_SIZE as i32;
        let image = Image::create_from_data(side, side, false, Format::RGB8, &bytes)
            .expect("chunk image data has the right size");
        let texture = ImageTexture::create_from_image(&image).expect("image is valid");
        let mut sprite = Sprite2D::new_alloc();
        sprite.set_texture(&texture);
        sprite.set_centered(false);
        sprite.set_texture_filter(TextureFilter::NEAREST);
        sprite.set_scale(Vector2::splat(TILE_PIXELS));
        // Chunks on the right and bottom edges stick out past the map;
        // show only the tiles on it.
        let (tiles_wide, tiles_high) = visible_tiles(map, pos);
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
        sprite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_pixels_use_terrain_colors() {
        let defs = TerrainDefs::builtin();
        let grass = defs.id_of("grass").unwrap();
        let rock = defs.id_of("rock").unwrap();
        let mut map = TileMap::new(40, 40, grass).unwrap();
        map.set_terrain(TilePos::new(33, 34), rock);

        let pixels = chunk_rgb(map.chunk(ChunkPos { x: 1, y: 1 }).unwrap(), &defs);
        assert_eq!(pixels.len(), (CHUNK_SIZE * CHUNK_SIZE * 3) as usize);
        let at = |x: usize, y: usize| {
            let i = (y * CHUNK_SIZE as usize + x) * 3;
            (pixels[i], pixels[i + 1], pixels[i + 2])
        };
        let color = |id| {
            let c = defs.get(id).color;
            (c.0, c.1, c.2)
        };
        assert_eq!(at(1, 2), color(rock));
        assert_eq!(at(0, 0), color(grass));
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
        };
        assert_eq!(draw_position(&view), (2.25, 3.25));
        view.path.clear();
        view.progress = 0;
        view.step_need = 0;
        assert_eq!(draw_position(&view), (2.0, 3.0));
    }

    #[test]
    fn tiles_are_32_pixels_on_screen() {
        assert_eq!(TILE_PIXELS, 32.0);
    }
}
