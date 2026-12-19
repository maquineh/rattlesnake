#![forbid(unsafe_code)]
// Os dois intervalos explícitos refletem os predicados dos contratos AnTT.
#[allow(clippy::manual_range_contains)]
mod snake_policy {
    include!(concat!(env!("OUT_DIR"), "/policy.rs"));
}
include!(concat!(env!("OUT_DIR"), "/lib.rs"));
