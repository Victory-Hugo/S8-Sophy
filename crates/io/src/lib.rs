//! Shared format readers, source identity and posterior stream combination.
mod combine;
pub mod delphy;
mod log;
pub mod newick;
pub use combine::{SPECS, run};
pub use log::{LogDecoder, LogRecord, Row, Table, load, parse_state, visit_log};
