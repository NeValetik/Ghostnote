//! Everything the `ghostnote` command-line tool and its MCP server can do, without a window or an
//! audio device. [`ops`] holds the operations; `main.rs` and [`mcp`] are two front doors to them.

pub mod compose;
pub mod edit;
pub mod live;
pub mod mcp;
pub mod ops;
pub mod output;
