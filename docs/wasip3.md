# WASI Preview 3 backend

Aster's backend is compiled for `wasm32-wasip3` as a WebAssembly component. It is not a `wasm32-unknown-unknown` module.

## Build requirements

- Rust stable 1.100 or newer with the `wasm32-wasip3` target.
- wasi-sdk 34 or newer.
- wasi-sdk's experimental cooperative-threading sysroot.
- A WASI 0.3 runtime with component-model threading and socket support.

Set `WASI_SDK_PATH` to the wasi-sdk installation and run:

```sh
./scripts/build-wasip3.sh
```

The component is emitted under `target/wasm32-wasip3/release/`. CI uploads the generated `*.wasm` component as the `aster-api-wasip3` artifact.

## Why the experimental sysroot?

Tokio is configured with its multi-thread runtime and networking. Tokio's WASI networking support is gated by `tokio_unstable`. The standard WASI SDK sysroot currently does not enable pthread-style thread creation; the experimental sysroot is required to exercise cooperative multithreading. Rust's linker must use that sysroot instead of the vendored default sysroot.

The build therefore sets:

- `CARGO_TARGET_WASM32_WASIP3_LINKER` to wasi-sdk's `wasm32-wasip3-clang`.
- `-Clink-self-contained=n` to avoid incompatible vendored wasi-libc objects.
- `--sysroot=.../experimental-coop-threads`.
- `-Wl,--export=cabi_realloc` as the current component-linking workaround.
- `--cfg=tokio_unstable` to enable Tokio's WASI networking implementation.

Cooperative multithreading remains an experimental toolchain/runtime capability. The runtime must enable component-model threading and grant the component the socket permissions needed to listen and connect.

## Runtime and deployment

This artifact is a WASI component, not a Linux executable. The existing native Dockerfile remains useful for local development and native deployments; it does not execute the WASI component. Deploy the component in a WASI 0.3 host that supports sockets and component-model threading, and provide PostgreSQL and ClickHouse connectivity through its network capability configuration.

The backend reads the same `ASTER_*` environment variables as the native build. The host must provide `ASTER_BIND_ADDR`, `ASTER_POSTGRES_URL`, `ASTER_CLICKHOUSE_URL`, `ASTER_CLICKHOUSE_USER`, and `ASTER_CLICKHOUSE_PASSWORD`.

## Important limitations

WASI networking and cooperative threads are still evolving. A successful compile does not prove that the selected runtime grants the correct network capabilities or that the PostgreSQL and ClickHouse connections work. The runtime integration test is a separate deployment gate.
