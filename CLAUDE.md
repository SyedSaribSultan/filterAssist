# filterAssist: context for AI coding sessions

Read this first when picking the project up on a new machine. It is the short version; the two documents it points to carry the detail.

- `docs/ARCHITECTURE.md`: how the product works, why each decision was made, what is and is not built.
- `docs/TESTING.md`: what has been verified on which machine, and the checklist for a new one.
- `README.md`: the user-facing description.

## What the product is

A local desktop app that turns a folder of photos and videos into an index an AI agent can read. A small vision model on the user's own computer describes every file; the app writes `INDEX.md` and `index.jsonl` into the folder and offers a fast viewer.

## Ground rules from the owner

1. Works on macOS and Windows at minimum (Linux is built too). Every change must keep all platforms compiling; the GitHub Actions build is the check.
2. Fully local. No login, no account, no cloud, no telemetry. Portable and usable immediately after download.
3. Modern, simple interface with a rich, fast viewing experience. The user chooses and downloads the model inside the app.
4. The end goal is handing a folder to an agent such as Claude, so the index format matters as much as the viewer.
5. No redundancy: one app copy, one release line, no stale files, no dead code. Clean up after builds (see "Housekeeping").
6. Do not run long or heavy model workloads on the owner's main development laptop. Keep local runs to short smoke tests; larger tests happen on other machines.

## Layout

- `crates/core`: the engine in Rust. No interface code. Everything testable lives here.
- `crates/cli`: `filterassist-cli`, the engine without a window.
- `src-tauri`: the Tauri 2 desktop shell. Thin: commands, events, window.
- `ui`: the React interface. Talks to the shell only through `ui/api.ts`.

## Everyday commands

```
npm install
npm run dev                                   # app with live reload
npm run typecheck
cargo test -p filterassist-core               # engine unit tests
cargo run -p filterassist-cli -- doctor       # what this machine reports
cargo run -p filterassist-cli -- index <folder> --model qwen3.5-2b
npm run build                                 # installer into target/release/bundle
```

## Releasing

Bump the version in `package.json`, `src-tauri/tauri.conf.json` and the three `Cargo.toml` files, commit, then push a tag `vX.Y.Z`. The tag build attaches installers for every platform to the GitHub release. Pushes to `main` build and store artifacts for testing; add `[skip ci]` to a commit message to skip that. Careful: a tag pointing at a `[skip ci]` commit is skipped too. In that case start the release build by hand with `gh workflow run build.yml --ref vX.Y.Z`.

## Housekeeping

- After a local `npm run build`, copy the app to Applications if wanted, then delete `target/release/bundle` so the system search does not show two apps.
- Models and helper programs live in the per-user data folder (`filterassist-cli doctor` prints it), not in the repository.
- Helper program versions are pinned in `crates/core/src/tools.rs`.
