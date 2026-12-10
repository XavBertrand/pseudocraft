pub mod nemo_regex;
pub mod nemo_wire;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub mod augmentation;
pub mod n6;
pub mod nemo_pipeline;
pub mod validation;
