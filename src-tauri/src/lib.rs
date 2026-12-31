//! Core pure-logic and mathematical modules of WattPulse, exposed as a library target
//! so the math proof & cross-engine parity guardrail can test them directly and fast.

#![allow(dead_code)]

pub mod app_catalog;
pub mod idle_policy;
pub mod msix;
pub mod savings;
pub mod sleep;
pub mod srum;
pub mod system_keep_awake;
pub mod tariff;
#[cfg(target_os = "windows")]
pub mod thermal;
pub mod thermal_history;
pub mod types;

#[cfg(test)]
mod math_guardrail_tests;
