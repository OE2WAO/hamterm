//! Mail über Funk (AX.25) zur OpenBCM-Box: Weg-Angaben und Einstellungen.

#[cfg(any(test, feature = "testbox"))]
pub mod bcmsim;
mod detect;
pub mod engine_link;
pub mod link;
pub mod mbl;
#[cfg(any(test, feature = "testbox"))]
pub mod mblsim;
pub mod openbcm;
pub mod route;
pub mod run;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod run_tests;
