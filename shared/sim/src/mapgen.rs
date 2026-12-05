//! Local map generation: elevation and moisture noise, turned into
//! terrain by the rules in `shared/data/mapgen.ron`, and trees from a
//! third noise field. The starting area, in the middle of the map, is kept
//! clear of rock walls and trees.
//!
//! The noise uses floats. Maps are generated once (on the server) and
//! saved, so they don't need to match bit for bit across machines.

use noise::{Fbm, MultiFractal, NoiseFn, Perlin};
use serde::Deserialize;

use crate::data::{DataError, Defs};
use crate::map::{MapError, TileMap, TilePos};
use crate::plant::PlantId;
use crate::rng::SimRng;
use crate::terrain::TerrainId;

/// The built-in rules, embedded in every binary.
const BUILTIN: &str = include_str!("../../data/mapgen.ron");

/// Random streams for each noise field, from the map's seed.
const ELEVATION_STREAM: u64 = 1;
const MOISTURE_STREAM: u64 = 2;
const TREE_NOISE_STREAM: u64 = 3;
const TREE_PLACE_STREAM: u64 = 4;

/// Most octaves a noise field may use.
const MAX_OCTAVES: usize = 8;

/// Map generation rules, as written in the data file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapGenSettings {
    pub elevation: NoiseSettings,
    pub moisture: NoiseSettings,
    pub bands: Vec<Band>,
    pub highest: String,
    pub land: LandRule,
    pub trees: TreeRule,
    pub start: StartRule,
}

/// Where trees grow: on the listed terrain, each tile by chance, with a
/// higher chance in forests (where the tree noise is above
/// `forest_above`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeRule {
    pub noise: NoiseSettings,
    pub plant: String,
    pub on: Vec<String>,
    /// Chance of a tree outside forests, 0 to 1.
    pub scattered: f64,
    pub forest_above: f64,
    /// Chance of a tree in forests, 0 to 1.
    pub forest: f64,
}

/// The starting area: tiles within `radius` of the map's middle get no
/// trees, and their rock walls become `floor`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRule {
    pub radius: u32,
    pub floor: String,
}

/// One noise field.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseSettings {
    pub frequency: f64,
    pub octaves: usize,
}

/// Elevations below `below` (and above the previous band) get `terrain`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub below: f64,
    pub terrain: BandTerrain,
}

/// What a band becomes.
#[derive(Debug, Clone, Deserialize)]
pub enum BandTerrain {
    /// One terrain type, by id.
    Terrain(String),
    /// Grass or soil, by moisture ([`LandRule`]).
    Land,
}

/// How moisture picks terrain on land.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandRule {
    pub dry: String,
    pub wet: String,
    pub wet_above: f64,
}

impl MapGenSettings {
    /// The rules built into the game.
    pub fn builtin() -> Self {
        Self::from_ron(BUILTIN).expect("built-in map generation rules are valid")
    }

    /// Reads and checks rules.
    pub fn from_ron(text: &str) -> Result<Self, DataError> {
        let settings: Self = ron::from_str(text)?;
        for (name, noise) in [
            ("elevation", &settings.elevation),
            ("moisture", &settings.moisture),
            ("trees", &settings.trees.noise),
        ] {
            if !(noise.frequency > 0.0 && noise.frequency.is_finite()) {
                return Err(invalid(name, "frequency must be above 0"));
            }
            if !(1..=MAX_OCTAVES).contains(&noise.octaves) {
                return Err(invalid(name, "octaves must be 1 to 8"));
            }
        }
        if !settings
            .bands
            .windows(2)
            .all(|pair| pair[0].below < pair[1].below)
        {
            return Err(invalid("bands", "bands must go up in order"));
        }
        let trees = &settings.trees;
        if ![trees.scattered, trees.forest]
            .iter()
            .all(|chance| (0.0..=1.0).contains(chance))
        {
            return Err(invalid("trees", "chances must be 0 to 1"));
        }
        Ok(settings)
    }
}

fn invalid(id: &str, reason: &'static str) -> DataError {
    DataError::Invalid {
        id: id.to_owned(),
        reason,
    }
}

/// Generation rules with terrain ids looked up, ready to make maps.
#[derive(Debug, Clone)]
pub struct MapGenerator {
    elevation: NoiseSettings,
    moisture: NoiseSettings,
    bands: Vec<(f64, Option<TerrainId>)>,
    highest: TerrainId,
    dry: TerrainId,
    wet: TerrainId,
    wet_above: f64,
    trees: TreeRule,
    tree: PlantId,
    tree_ground: Vec<TerrainId>,
    start_radius: u32,
    start_floor: TerrainId,
}

impl MapGenerator {
    pub fn new(settings: &MapGenSettings, defs: &Defs) -> Result<Self, DataError> {
        let lookup = |name: &str| {
            defs.terrain
                .id_of(name)
                .ok_or_else(|| DataError::UnknownTerrain(name.to_owned()))
        };
        let bands = settings
            .bands
            .iter()
            .map(|band| {
                let terrain = match &band.terrain {
                    BandTerrain::Terrain(name) => Some(lookup(name)?),
                    BandTerrain::Land => None,
                };
                Ok((band.below, terrain))
            })
            .collect::<Result<_, DataError>>()?;
        let trees = &settings.trees;
        let tree = defs
            .plants
            .id_of(&trees.plant)
            .ok_or_else(|| DataError::UnknownPlant(trees.plant.clone()))?;
        let tree_ground = trees
            .on
            .iter()
            .map(|name| lookup(name))
            .collect::<Result<_, DataError>>()?;
        Ok(Self {
            elevation: settings.elevation.clone(),
            moisture: settings.moisture.clone(),
            bands,
            highest: lookup(&settings.highest)?,
            dry: lookup(&settings.land.dry)?,
            wet: lookup(&settings.land.wet)?,
            wet_above: settings.land.wet_above,
            trees: trees.clone(),
            tree,
            tree_ground,
            start_radius: settings.start.radius,
            start_floor: lookup(&settings.start.floor)?,
        })
    }

    /// The chance of a tree on suitable ground, from the tree noise.
    pub fn tree_chance(&self, tree_noise: f64) -> f64 {
        if tree_noise > self.trees.forest_above {
            self.trees.forest
        } else {
            self.trees.scattered
        }
    }

    /// The terrain for an elevation and moisture.
    pub fn terrain_at(&self, elevation: f64, moisture: f64) -> TerrainId {
        let band = self
            .bands
            .iter()
            .find(|(below, _)| elevation < *below)
            .map(|(_, terrain)| *terrain);
        match band {
            None => self.highest,
            Some(Some(terrain)) => terrain,
            Some(None) if moisture > self.wet_above => self.wet,
            Some(None) => self.dry,
        }
    }

    /// Makes a map from a seed.
    pub fn generate(&self, width: u32, height: u32, seed: u64) -> Result<TileMap, MapError> {
        let mut map = TileMap::new(width, height, self.highest)?;
        let elevation = noise_field(&self.elevation, seed, ELEVATION_STREAM);
        let moisture = noise_field(&self.moisture, seed, MOISTURE_STREAM);
        let tree_noise = noise_field(&self.trees.noise, seed, TREE_NOISE_STREAM);
        let mut placing = SimRng::stream(seed, TREE_PLACE_STREAM);
        // The same middle the starting colonists spawn around.
        let (mid_x, mid_y) = (width as i64 / 2, height as i64 / 2);
        let start_radius = i64::from(self.start_radius);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let point = [f64::from(x), f64::from(y)];
                let (dx, dy) = (i64::from(x) - mid_x, i64::from(y) - mid_y);
                let in_start = dx * dx + dy * dy <= start_radius * start_radius;
                let mut terrain = self.terrain_at(elevation.get(point), moisture.get(point));
                if in_start && terrain == self.highest {
                    terrain = self.start_floor;
                }
                let pos = TilePos::new(x, y);
                map.set_terrain(pos, terrain);
                // One roll per tile, so where trees can grow doesn't move
                // the others.
                let roll = placing.below(1_000_000) as f64 / 1_000_000.0;
                if !in_start
                    && self.tree_ground.contains(&terrain)
                    && roll < self.tree_chance(tree_noise.get(point))
                {
                    map.set_plant(pos, Some(self.tree));
                }
            }
        }
        map.take_changed_chunks();
        Ok(map)
    }
}

fn noise_field(settings: &NoiseSettings, seed: u64, stream: u64) -> Fbm<Perlin> {
    let noise_seed = SimRng::stream(seed, stream).next_u64() as u32;
    Fbm::<Perlin>::new(noise_seed)
        .set_octaves(settings.octaves)
        .set_frequency(settings.frequency)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Defs;

    const RULES: &str = r#"(
        elevation: (frequency: 0.02, octaves: 4),
        moisture: (frequency: 0.03, octaves: 3),
        bands: [
            (below: -0.4, terrain: Terrain("deep_water")),
            (below: -0.2, terrain: Terrain("shallow_water")),
            (below: -0.1, terrain: Terrain("sand")),
            (below: 0.5, terrain: Land),
            (below: 0.6, terrain: Terrain("rock")),
        ],
        highest: "rock_wall",
        land: (dry: "soil", wet: "grass", wet_above: 0.0),
        trees: (
            noise: (frequency: 0.05, octaves: 3),
            plant: "tree",
            on: ["grass", "soil"],
            scattered: 0.05,
            forest_above: 0.2,
            forest: 0.5,
        ),
        start: (radius: 8, floor: "rock"),
    )"#;

    fn generator() -> MapGenerator {
        let defs = Defs::builtin();
        MapGenerator::new(&MapGenSettings::from_ron(RULES).unwrap(), &defs).unwrap()
    }

    fn id(name: &str) -> TerrainId {
        Defs::builtin().terrain.id_of(name).unwrap()
    }

    #[test]
    fn elevation_bands_pick_terrain() {
        let generator = generator();
        assert_eq!(generator.terrain_at(-0.9, 0.0), id("deep_water"));
        assert_eq!(generator.terrain_at(-0.3, 0.0), id("shallow_water"));
        assert_eq!(generator.terrain_at(-0.15, 0.0), id("sand"));
        assert_eq!(generator.terrain_at(0.55, 0.0), id("rock"));
        assert_eq!(generator.terrain_at(0.7, 0.0), id("rock_wall"));
    }

    #[test]
    fn forests_grow_trees_more_densely() {
        let generator = generator();
        assert_eq!(generator.tree_chance(0.1), 0.05);
        assert_eq!(generator.tree_chance(0.3), 0.5);
    }

    fn plants(map: &TileMap) -> Vec<Option<PlantId>> {
        let mut plants = Vec::new();
        for y in 0..map.height() as i32 {
            for x in 0..map.width() as i32 {
                plants.push(map.plant(TilePos::new(x, y)));
            }
        }
        plants
    }

    #[test]
    fn trees_grow_only_on_grass_and_soil() {
        let map = generator().generate(120, 120, 3).unwrap();
        let ground = [id("grass"), id("soil")];
        let mut trees = 0;
        for (terrain, plant) in tiles(&map).into_iter().zip(plants(&map)) {
            if plant.is_some() {
                trees += 1;
                assert!(ground.contains(&terrain), "a tree on {terrain:?}");
            }
        }
        assert!(trees > 0);
    }

    #[test]
    fn the_starting_area_has_no_walls_or_trees() {
        let wall = id("rock_wall");
        for seed in 1..=20 {
            let map = generator().generate(60, 60, seed).unwrap();
            for y in 22..=38 {
                for x in 22..=38 {
                    let pos = TilePos::new(x, y);
                    if (x - 30) * (x - 30) + (y - 30) * (y - 30) > 64 {
                        continue;
                    }
                    assert_ne!(map.terrain(pos), Some(wall), "seed {seed} {pos:?}");
                    assert_eq!(map.plant(pos), None, "seed {seed} {pos:?}");
                }
            }
        }
    }

    #[test]
    fn band_edges_belong_to_the_band_above() {
        let generator = generator();
        assert_eq!(generator.terrain_at(-0.4, 0.0), id("shallow_water"));
        assert_eq!(generator.terrain_at(0.5, 0.0), id("rock"));
    }

    #[test]
    fn moisture_picks_grass_or_soil_on_land() {
        let generator = generator();
        assert_eq!(generator.terrain_at(0.2, 0.3), id("grass"));
        assert_eq!(generator.terrain_at(0.2, -0.3), id("soil"));
        assert_eq!(generator.terrain_at(0.2, 0.0), id("soil"));
    }

    #[test]
    fn generates_a_map_of_the_requested_size() {
        let map = generator().generate(70, 40, 1).unwrap();
        assert_eq!((map.width(), map.height()), (70, 40));
        assert!(generator().generate(0, 40, 1).is_err());
    }

    fn tiles(map: &TileMap) -> Vec<TerrainId> {
        let mut tiles = Vec::new();
        for y in 0..map.height() as i32 {
            for x in 0..map.width() as i32 {
                tiles.push(map.terrain(TilePos::new(x, y)).unwrap());
            }
        }
        tiles
    }

    #[test]
    fn the_same_seed_gives_the_same_map() {
        let generator = generator();
        assert_eq!(
            tiles(&generator.generate(80, 60, 9).unwrap()),
            tiles(&generator.generate(80, 60, 9).unwrap())
        );
        assert_eq!(
            plants(&generator.generate(80, 60, 9).unwrap()),
            plants(&generator.generate(80, 60, 9).unwrap())
        );
    }

    #[test]
    fn different_seeds_give_different_maps() {
        let generator = generator();
        assert_ne!(
            tiles(&generator.generate(80, 60, 9).unwrap()),
            tiles(&generator.generate(80, 60, 10).unwrap())
        );
    }

    #[test]
    fn built_in_rules_make_land_and_water() {
        let defs = Defs::builtin();
        let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs).unwrap();
        let water = [id("deep_water"), id("shallow_water")];
        for seed in 1..=5 {
            let tiles = tiles(&generator.generate(250, 250, seed).unwrap());
            let wet = tiles.iter().filter(|t| water.contains(t)).count();
            assert!(
                wet > 0 && wet < tiles.len() / 2,
                "seed {seed}: {wet} water tiles"
            );
        }
    }

    #[test]
    fn built_in_rules_make_mountains_and_forests() {
        let defs = Defs::builtin();
        let generator = MapGenerator::new(&MapGenSettings::builtin(), &defs).unwrap();
        let wall = id("rock_wall");
        for seed in 1..=5 {
            let map = generator.generate(250, 250, seed).unwrap();
            let all = tiles(&map).len();
            let walls = tiles(&map).iter().filter(|&&t| t == wall).count();
            let trees = plants(&map).iter().flatten().count();
            assert!(walls > 0 && walls < all / 5, "seed {seed}: {walls} walls");
            assert!(
                trees > all / 50 && trees < all / 4,
                "seed {seed}: {trees} trees"
            );
        }
    }

    #[test]
    fn refuses_unknown_terrain_and_plants() {
        let bad = RULES.replace("\"tree\"", "\"cactus\"");
        let err = MapGenerator::new(&MapGenSettings::from_ron(&bad).unwrap(), &Defs::builtin())
            .unwrap_err();
        assert!(matches!(err, DataError::UnknownPlant(name) if name == "cactus"));
    }

    #[test]
    fn refuses_unknown_terrain() {
        let bad = RULES.replace("\"sand\"", "\"lava\"");
        let err = MapGenerator::new(&MapGenSettings::from_ron(&bad).unwrap(), &Defs::builtin())
            .unwrap_err();
        assert!(matches!(err, DataError::UnknownTerrain(name) if name == "lava"));
    }

    #[test]
    fn refuses_bands_out_of_order() {
        let bad = RULES.replace("below: -0.1", "below: -0.3");
        assert!(matches!(
            MapGenSettings::from_ron(&bad),
            Err(DataError::Invalid { .. })
        ));
    }

    #[test]
    fn refuses_bad_noise_settings() {
        for bad in [
            RULES.replace("octaves: 4", "octaves: 0"),
            RULES.replace("frequency: 0.02", "frequency: 0.0"),
        ] {
            assert!(matches!(
                MapGenSettings::from_ron(&bad),
                Err(DataError::Invalid { .. })
            ));
        }
    }
}
