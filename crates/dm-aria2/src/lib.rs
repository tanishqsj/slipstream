//! Supervised `aria2c.exe` daemon, JSON-RPC 2.0 client, WebSocket event stream,
//! expired-link Hot-Swap helper, and background telemetry poller.

pub mod poller;
pub mod rpc;
pub mod supervisor;
pub mod ws;

pub use poller::{EngineEvent, PollerCommand, PollerHandle, spawn_poller};
pub use rpc::{Aria2Client, RpcError, decorate_hd_status};
pub use supervisor::{Aria2Config, Aria2Supervisor, RpcDescriptor, locate_aria2c};
pub use ws::{Aria2Event, spawn_ws_listener};
