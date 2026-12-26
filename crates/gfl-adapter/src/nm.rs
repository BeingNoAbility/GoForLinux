//! Re-export shared NetworkManager `.nmconnection` keyfile generator from `gfl-schema`
//! (single source of truth shared between `gfl-adapter` and target-side `gfl-agent pam-unlock`).

pub use gfl_schema::{NM_CONNECTION_PATH, render_wifi_keyfile};
