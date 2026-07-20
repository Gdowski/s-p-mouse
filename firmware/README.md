# firmware

Rust firmware for the nRF52840 (Seeed XIAO nRF52840 Sense).

## Build

```bash
cargo build
cargo clippy -- -D warnings
cargo fmt
```

The target `thumbv7em-none-eabihf` is set in `.cargo/config.toml`.
