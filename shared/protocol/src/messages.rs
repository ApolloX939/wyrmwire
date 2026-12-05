//! The messages between clients and world servers.

use serde::{Deserialize, Serialize};

/// A tile position on a map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
}

/// From a client to a world server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// The first message on a connection.
    Hello(Hello),
    /// Something the player asks the map to do.
    Command(WireCommand),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_version: u32,
    /// The login ticket from the account service, as it was issued.
    pub ticket: Vec<u8>,
}

/// A player command. Terrain and colonist ids are checked by the server
/// before they reach the sim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireCommand {
    /// For tests and debugging until building exists.
    SetTerrain { tile: Tile, terrain: u16 },
    /// Each colonist gets its own tile: the target or the nearest free
    /// one.
    MoveTo { colonist: u32, target: Tile },
    /// Spreads the colonists evenly along the line from `from` to `to`,
    /// one per tile, in order along it. Each colonist at most once.
    MoveLine {
        colonists: Vec<u32>,
        from: Tile,
        to: Tile,
    },
    /// Marks the tiles from `from` to `to` (both included) for work, or
    /// clears their marks.
    Mark {
        from: Tile,
        to: Tile,
        tool: WireTool,
    },
    /// Sets a colonist's priority for a work type (by its position in the
    /// fixed order): 0 off, otherwise 1 to 4.
    SetPriority {
        colonist: u32,
        work: u8,
        priority: u8,
    },
    /// Switches between checkboxes and numbered priorities.
    SetNumberedPriorities { numbered: bool },
    /// Adds the tiles from `from` to `to` (both included) to the
    /// stockpile zones, or with `add` false, takes them out.
    Zone { from: Tile, to: Tile, add: bool },
}

/// What a mark command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireTool {
    Mine,
    Chop,
    Cancel,
    Haul,
}

/// From a world server to a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The server accepted the Hello.
    Welcome(Welcome),
    /// The server refused the Hello and will close the connection.
    Rejected(RejectReason),
    /// The whole map the player is viewing.
    MapSnapshot(MapSnapshot),
    /// What changed on that map in one tick.
    TickUpdate(TickUpdate),
    /// The server is about to close the connection, and why.
    Closing(CloseReason),
}

/// Why a server closed a connection that had joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseReason {
    /// The same account joined again on another connection.
    JoinedElsewhere,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The world's current tick.
    pub tick: u64,
}

/// Why a server refused a connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    /// The client's protocol version differs from the server's.
    VersionMismatch {
        server: u32,
    },
    BadTicket,
    Banned,
    Full,
    /// The ticket is too old; the client should get a fresh one.
    TicketExpired,
    /// The ticket names another world server.
    TicketForAnotherWorld,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapSnapshot {
    /// The tick this state is from (after it ran).
    pub tick: u64,
    pub width: u32,
    pub height: u32,
    /// Every chunk, row by row.
    pub chunks: Vec<WireChunk>,
    pub colonists: Vec<WireColonist>,
    /// Numbered work priorities instead of checkboxes.
    pub numbered_priorities: bool,
    /// Every tile with work done on it so far.
    pub work_progress: Vec<WireProgress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickUpdate {
    /// The tick that just ran.
    pub tick: u64,
    /// Chunks whose terrain changed, in full.
    pub chunks: Vec<WireChunk>,
    /// Colonists that are new or whose route changed, in full.
    pub colonists: Vec<WireColonist>,
    /// Colonists that only moved along their route.
    pub motion: Vec<WireMotion>,
    pub removed_colonists: Vec<u32>,
    /// Numbered work priorities instead of checkboxes.
    pub numbered_priorities: bool,
    /// Tiles whose work done changed; 0 means none is left.
    pub work_progress: Vec<WireProgress>,
}

/// Work done on a tile so far, in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireProgress {
    pub tile: Tile,
    pub done: u32,
}

/// One 32x32 chunk's layers, each run-length encoded row by row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireChunk {
    /// Position in chunks.
    pub x: u32,
    pub y: u32,
    /// Terrain ids.
    pub terrain: Vec<Run>,
    /// Plants: [`NO_PLANT`](crate::NO_PLANT), or the plant id plus 1.
    pub plants: Vec<Run>,
    /// Stacks of items, by tile index in row order, lowest first.
    pub items: Vec<WireStack>,
    /// Work marks, by tile index in row order, lowest first.
    pub marks: Vec<WireMark>,
    /// Stockpile zones: 1 for a zoned tile, 0 otherwise.
    pub zones: Vec<Run>,
}

/// A work mark on one tile of a chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMark {
    /// The tile, in row order: `y * 32 + x` inside the chunk.
    pub index: u16,
    /// 0 mine, 1 chop, 2 haul.
    pub mark: u8,
}

/// Items lying on one tile of a chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireStack {
    /// The tile, in row order: `y * 32 + x` inside the chunk.
    pub index: u16,
    pub item: u16,
    pub count: u16,
}

/// `length` tiles in a row with the same value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub value: u16,
    pub length: u16,
}

/// A colonist's progress along the route it was last sent. Its path is
/// the end of that route, `path_left` tiles long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMotion {
    pub id: u32,
    pub tile: Tile,
    /// Tiles still to walk.
    pub path_left: u32,
    pub progress: u32,
    pub step_need: u32,
    pub searching: bool,
}

/// A colonist's full state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireColonist {
    pub id: u32,
    pub name: String,
    pub tile: Tile,
    /// Tiles still to walk, next first.
    pub path: Vec<Tile>,
    /// Progress into the next step, out of `step_need`.
    pub progress: u32,
    pub step_need: u32,
    /// Whether the path is still a best guess.
    pub searching: bool,
    /// Work priorities by work type, in the fixed order: 0 off, otherwise
    /// 1 to 4.
    pub priorities: Vec<u8>,
    pub job: Option<WireJob>,
    /// Items the colonist is carrying.
    pub carrying: Option<WireCarry>,
}

/// Items a colonist carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCarry {
    pub item: u16,
    pub count: u16,
}

/// A colonist's job: a work type (by its position in the fixed order) on
/// a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireJob {
    pub work: u8,
    pub target: Tile,
}
