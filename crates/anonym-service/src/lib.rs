//! Headless persistence for pseudonymization cases.
mod storage;

pub use storage::{
    Case, CaseDetails, LoadedCase, Revision, STORAGE_SCHEMA_VERSION, Store, StoreError,
};
