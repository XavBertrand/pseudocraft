pub mod nemo_regex;
pub mod nemo_wire;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub mod augmentation;
#[cfg(feature = "experimental-capture")]
pub mod capture;
pub mod infer;
pub mod n6;
pub mod native;
pub mod nemo_pipeline;
pub mod prepare;
pub mod validation;

pub mod qwen_compact;

#[cfg(feature = "c11-boundary")]
pub mod c11_boundary;
