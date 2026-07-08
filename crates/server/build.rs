// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the proto contracts into Rust (tonic services + prost types).
//! buf owns lint/breaking/TS-codegen; Rust codegen is cargo-native so the
//! build needs no system protoc (ADR-001).

// set_var is sound here: build scripts run single-threaded, before any
// compilation begins.
#![allow(unsafe_code)]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: build scripts run single-threaded before compilation begins.
    unsafe {
        std::env::set_var("PROTOC", protoc_bin_vendored::protoc_bin_path()?);
    }

    let protos = [
        "../../proto/events/v1/common.proto",
        "../../proto/events/v1/event.proto",
        "../../proto/events/v1/rsvp.proto",
        "../../proto/events/v1/link.proto",
        "../../proto/events/v1/calendar_source.proto",
        "../../proto/events/v1/attachment.proto",
        "../../proto/events/v1/auth.proto",
    ];
    tonic_prost_build::configure()
        .build_client(false)
        .compile_protos(&protos, &["../../proto"])?;

    for p in protos {
        println!("cargo:rerun-if-changed={p}");
    }
    Ok(())
}
