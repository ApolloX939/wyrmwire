//! Draws a local map: one 32x32-pixel texture per chunk, one pixel per
//! tile in its terrain's color, scaled up to the tile size.

use godot::classes::canvas_item::TextureFilter;
use godot::classes::image::Format;
use godot::classes::{INode2D, Image, ImageTexture, Node2D, Sprite2D};
use godot::prelude::*;
use wyrmwire_sim::map::{CHUNK_SIZE, Chunk, ChunkPos, TileMap, TilePos};
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};
use wyrmwire_sim::terrain::{TerrainDefs, TerrainId};

/// A tile's size on screen at 1x zoom, in pixels.
pub const TILE_PIXELS: f32 = 32.0;

/// Largest map side the view will generate.
const MAX_SIDE: i64 = 2_000;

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

/// Generates a local map and draws it, one sprite per chunk.
#[derive(GodotClass)]
#[class(base = Node2D)]
pub struct MapView {
    base: Base<Node2D>,
    defs: TerrainDefs,
    generator: MapGenerator,
    map: Option<TileMap>,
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
            map: None,
            seed: 0,
        }
    }
}

#[godot_api]
impl MapView {
    /// Generates a map from a seed and draws it, replacing any old one.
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
        self.map = Some(map);
    }

    /// The seed of the current map.
    #[func]
    fn map_seed(&self) -> i64 {
        self.seed as i64
    }

    /// The current map's size on screen at 1x zoom, in pixels.
    #[func]
    fn map_pixel_size(&self) -> Vector2 {
        self.map.as_ref().map_or(Vector2::ZERO, |map| {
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
        let map = self.map.as_ref()?;
        map.terrain(TilePos::new(i32::try_from(x).ok()?, i32::try_from(y).ok()?))
    }

    /// Removes the old map's sprites right away.
    fn clear(&mut self) {
        let children = self.base().get_children();
        for child in children.iter_shared() {
            self.base_mut().remove_child(&child);
            child.free();
        }
        self.map = None;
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
    fn tiles_are_32_pixels_on_screen() {
        assert_eq!(TILE_PIXELS, 32.0);
    }
}
