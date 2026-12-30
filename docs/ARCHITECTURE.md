# How filterAssist works

## The pipeline

Opening a folder runs five stages. The first four finish quickly, so the folder is browsable before any AI work starts.

1. **Scan** (`pipeline.rs`). Walks the folder, skipping hidden folders and `.filterassist`. Each file gets a cheap fingerprint: its size plus a hash of the first and last 64 KB. That is how renamed or moved files keep their descriptions and changed files are redone.
2. **Facts** (`media.rs`). One `exiftool` call per batch of 80 files reads camera, lens, exposure, dimensions, duration, GPS and capture time. The model never guesses these.
3. **Previews** (`media.rs`). One `ffmpeg` pass per still produces a 1280 px preview, a 420 px thumbnail and a 9x8 grey fingerprint. RAW files use the JPEG the camera embeds, not a full RAW development. Videos get three to six evenly spaced frames. On macOS, `sips` is the fallback decoder.
4. **People** (`faces.rs`, `people.rs`). Every preview, and every sampled frame of a video, is searched for faces. Each face is straightened and turned into 128 numbers that say whose face it is. Faces that are alike become one person. See "People".
5. **Describe** (`llm.rs`). A local `llama-server` process loads the chosen model. Each file's preview (or a clip's frames) is sent with a prompt and a JSON schema, so every answer parses. Near-identical consecutive stills (bursts, brackets) are grouped by fingerprint and described once.

After each stage, and every 20 descriptions, `export.rs` rewrites `INDEX.md` and `index.jsonl`.

## What is stored where

| Location | Contents |
|---|---|
| `<folder>/INDEX.md` | Summary plus one entry per file, for agents and people |
| `<folder>/index.jsonl` | One JSON record per file with all fields |
| `<folder>/.filterassist/index.db` | SQLite database, the source of truth: files, faces, people |
| `<folder>/.filterassist/thumbs/` | Thumbnails, previews, video frames |
| Per-user data folder | Models (the face models in `models/faces`), helper programs, `settings.json`, `speeds.json` (measured model speed on this machine) |

The per-user data folder is `~/Library/Application Support/filterAssist` on macOS, `%LOCALAPPDATA%\filterAssist` on Windows and `~/.local/share/filterAssist` on Linux. `FILTERASSIST_HOME` overrides it.

## Decisions and their reasons

**Tauri 2 with a Rust engine.** Installers are 2 to 6 MB. The first version used Electron and a TypeScript engine; it was replaced for size and removed from history.

**llama.cpp as the model runtime.** It is the only runtime that covers every target: Metal on macOS, Vulkan or CUDA on Windows and Linux, CPU everywhere. It runs as a separate `llama-server` process speaking the OpenAI chat API, which also lets users point the app at Ollama or LM Studio instead. MLX is faster on Apple Silicon but macOS-only.

**Helper programs are downloaded, not bundled.** `llama-server`, `ffmpeg` and `exiftool` are fetched on first use from their publishers, at versions pinned in `tools.rs`. That keeps the installer small and keeps their licences separate from ours. If the GPU build of the runtime fails to start (old drivers, memory caps on integrated graphics), the app retries with the CPU build.

**Models are GGUF files from Hugging Face.** The curated list in `models.rs` is all Apache-2.0: SmolVLM2 500M, Qwen3.5 0.8B / 2B / 4B, Gemma 4 E2B / E4B. The recommendation adapts to the machine (see "Model recommendation"). Any repository with a vision projector file can be added by name.

**The index lives inside the folder.** It travels with the drive and needs no app to read. `INDEX.md` is the entry point for an agent; `index.jsonl` is for searching.

**Search is word matching in the interface.** All records are held in memory, which is instant up to tens of thousands of files. Search by meaning (embeddings) is not built.

## People

**Two small models, run inside the app.** YuNet finds faces and five points on each (eyes, nose tip, mouth corners). SFace turns a face into 128 numbers. Both come from OpenCV Zoo, YuNet under MIT and SFace under Apache-2.0, and are downloaded on first use at a pinned revision (39 MB). They run in pure Rust with the `rten` crate, so there is no extra program to download and the installer grows by about 2 MB. The better known InsightFace models were not used: their weights are for non-commercial research only.

**Which faces count.** The detector looks at the 1280 px preview shrunk to 640 px. A face is kept when the detector is at least 0.75 sure and the face is at least 40 px on its shorter side. Smaller faces have too few pixels to tell people apart.

**Grouping** (`people.rs`). A new face is compared with the people that exist. It joins the nearest one when the mean of its three best matches there is 0.46 or more, otherwise it becomes a new person. Afterwards two groups whose average faces match at 0.58 or more become one. Two faces in the same picture are never the same person.

**What stays true.** A face that has a person keeps it. A later run only adds faces and joins groups, so "Person 7" is the same person tomorrow. A number is never given out twice. A person with a name is never joined to another person with a name, and the named one survives a join. When the owner joins two people by hand, that is kept. A changed file is looked at again; a moved or renamed file keeps its faces.

**Where it shows.** `who` in `index.jsonl`, a "People" line per file and a list of the people in more than one file in `INDEX.md`, the row of faces in the viewer, and `filterassist-cli people`.

**While faces are still being looked for** the viewer already shows who was found so far. Every 1.5 seconds or more the new faces are grouped, the result is sent to the window, and the grouping is taken back. The one that counts happens once, at the end, with all faces at hand.

**Cost.** About 50 ms of one processor core per photo on an M3 Max. The work uses 1 thread at the cool pace, 2 at automatic and 4 at full speed: more threads did not finish sooner and only made heat.

**Limits.** SFace is a small model. Children, faces seen from the side, sunglasses and very small faces are split or mixed up more often than in the test below. A wrong group cannot be taken apart in the app yet: only joined.

## Automatic pacing

Long runs should not overheat a laptop. `pace.rs` decides how long to rest after each file; `thermal.rs` supplies what the system reports.

**Signals**

| Signal | macOS | Windows | Linux |
|---|---|---|---|
| System heat level | Yes: the public thermal state (normal, warm, hot, critical) | No: not available without admin rights | Yes: hottest thermal zone |
| On battery, low-power mode | Yes | Yes | Battery only |
| Model generation speed | Yes | Yes | Yes |

The model's speed is the universal signal. `llama-server` reports tokens per second for each reply. The first three files set a baseline; after that, a smoothed speed below 80% of the best seen counts as warm and below 60% as hot. This is what thermal throttling looks like from inside, and it needs no sensor.

**Control**

Rest time is a multiple of the time just spent working, capped at 30 seconds. After each file:

- normal: the multiple falls by 0.1
- warm: it rises by 0.25
- hot: it rises by 0.75, to at least 1.0
- critical: maximum, and the run holds until the system leaves the critical state (up to ten minutes; Automatic and Cool only)

It rises faster than it falls on purpose.

**Modes** (the `pace` setting)

| Mode | Behaviour |
|---|---|
| `auto` (default) | Starts at 0.25, adapts as above; on battery or in low-power mode the multiple never drops below 0.75 |
| `cool` | Never below 1.0; one preview worker; helper programs run at background priority |
| `fast` | Never rests, whatever the heat or power source; four preview workers |

Thread count is set once when the model loads. It matters only for the CPU build of the runtime (a quarter, half or three quarters of the logical cores for cool, auto and fast); on a graphics chip it is fixed low.

**Not tuned yet.** The thresholds above are first guesses. They have only been exercised on one Apple Silicon laptop on a short run. See `TESTING.md` for what to watch.

**No admin rights are requested.** Raw temperatures and power draw in watts would need them on macOS and Windows. The owner is open to an optional permission prompt; it was left out until testing shows the current signals are not enough.

## Model recommendation

The Settings panel marks one model "Recommended for this computer" and gives the reason. Both come from `recommend` in `models.rs`, so the label is never fixed text.

**The ladder.** Only the three quick Qwen models are ever recommended: 4B, 2B, 0.8B. Larger models can be listed or added, but the recommendation stops at 4B on any machine, because describing a folder needs pace more than polish.

**Step 1, memory.** The largest ladder model whose memory requirement the machine meets (4B from 12 GB, 2B from 8 GB, 0.8B below).

**Step 2, measured speed.** `speed.rs` keeps seconds per photo for each model in `speeds.json`. Two sources write it:

| Source | When | What it measures |
|---|---|---|
| Speed check | Right after a download in the app, or `filterassist-cli speed` | One generated test card the size of a real preview |
| Describe run | The end of any run that described three or more photos | The median time per photo, which one slow first photo cannot distort |

A model that takes more than 8 seconds per photo (`QUICK_SECONDS`) counts as slow on that machine, and the recommendation steps down to the next lighter model. If every model is slow, the quickest measured one is recommended.

**The figures belong to one machine.** The file records the processor, memory and runtime build it was measured with. On a different machine, or after switching between graphics and CPU builds, the figures are ignored and measured again.

**Not tuned yet.** The 8 second threshold is a first guess, set before any measurement on a slow machine. A custom endpoint (Ollama, LM Studio) is not measured.

## Status

Built: the full pipeline, people grouped by face, the viewer, the model manager, automatic pacing, the command-line tool, installers for five targets.

Not built:

- search by meaning
- taking one face out of a wrong group
- audio transcripts and scene detection for video
- Blackmagic RAW and RED raw decoding (they get facts only)
- signed and notarised installers, auto-update
- a stall timeout on downloads (a silent connection is not detected; pause and continue works)
