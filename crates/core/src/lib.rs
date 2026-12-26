//! The filterAssist engine: scan a folder, read facts, build previews, describe with a local
//! vision model, and write an index for people and AI agents. No UI code lives here.
pub mod db;
pub mod export;
pub mod faces;
pub mod llm;
pub mod media;
pub mod models;
pub mod pace;
pub mod paths;
pub mod people;
pub mod pipeline;
pub mod settings;
pub mod speed;
pub mod thermal;
pub mod tools;
pub mod types;
pub mod util;
