//! Map generation results for a fixed seed. The noise uses floats; this
//! shows whether Windows and Linux (both run in CI) make the same map.

use wyrmwire_sim::data::Defs;
use wyrmwire_sim::map_sim::MapSim;
use wyrmwire_sim::mapgen::{MapGenSettings, MapGenerator};

// Recorded once. A mismatch means the rules, the noise library, or the
// platform changed the map.
#[test]
fn seed_42_always_makes_the_same_map() {
    let generator = MapGenerator::new(&MapGenSettings::builtin(), &Defs::builtin()).unwrap();
    let map = generator.generate(250, 250, 42).unwrap();
    assert_eq!(
        MapSim::new(map, Defs::builtin(), 0, 0).state_hash(),
        RECORDED
    );
}
const RECORDED: u64 = 12954538493918718599;
