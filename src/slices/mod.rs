//! Vertical Slices. Jeder Slice besitzt UI + Logik + Persistenz + Tests und
//! importiert ausschließlich `kernel` sowie externe Crates — nie einen anderen Slice.

pub mod auto;
pub mod crops;
pub mod export_cewe;
pub mod frames;
pub mod immich;
pub mod layout;
pub mod photos;
pub mod preview;
pub mod project;
pub mod sections;
pub mod settings;
pub mod spans;
pub mod weights;
