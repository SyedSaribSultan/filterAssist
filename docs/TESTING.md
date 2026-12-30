# Testing filterAssist on a new machine

Use this when moving to another computer. It says what is already known to work, what is not, and what to record.

## What has been verified so far

| Area | Apple Silicon laptop (M5, 16 GB) | Larger Mac | Windows | Linux |
|---|---|---|---|---|
| Installers build in GitHub Actions | Yes | Yes | Yes | Yes |
| App opens, shows a folder's thumbnails | Yes | Not run | Not run | Not run |
| Scan, facts, previews (JPEG, HEIC, MP4) | Yes | Not run | Not run | Not run |
| Descriptions with Qwen3.5 2B | Yes, via the command-line tool | Not run | Not run | Not run |
| Descriptions started from the app's button | Not run | Not run | Not run | Not run |
| Descriptions with Qwen3.5 4B | Not run | Yes, speed check only | Not run | Not run |
| People grouped by face | Not run | Yes, via the command-line tool (see below) | Not run | Not run |
| People row, filter, naming, joining, Home and the folder menu in the app | Not run | Yes, buttons pressed by a script in the running app, on 440 altered copies of two photos | Not run | Not run |
| Another folder opened in the middle of a scan, and the first one going on later | Not run | Yes, the same way | Not run | Not run |
| Other models (Gemma, SmolVLM2) | Not run | Not run | Not run | Not run |
| Model recommendation and speed check | Not run | Yes, via the command-line tool | Not run | Not run |
| Speed check started by a download in the app | Not run | Not run | Not run | Not run |
| Real camera RAW files | Not run | Not run | Not run | Not run |
| Automatic pacing: battery rest | Yes | Not run | Not run | Not run |
| Automatic pacing: reaction to real heat | Not run | Not run | Not run | Not run |
| Model manager, detail panel, search, editing | Not clicked through | Not run | Not run | Not run |

The "Larger Mac" column is a MacBook Pro M3 Max with 64 GB. The Qwen3.5 4B and recommendation rows date from version 0.4.0, face grouping from 0.5.0, and the People row, Home and second folder rows from 0.6.0. Its Qwen3.5 2B run was a four-photo smoke test.

Unit tests cover the pacing logic, the model recommendation, the stored speed figures, the grouping of faces, the straightening of a face and the storage of faces and people (`cargo test -p filterassist-core`).

## People grouped by face

Measured on 27 December 2026 on the MacBook Pro M3 Max with `filterassist-cli index <folder> --no-describe`. The folder held 831 press photos of 245 people from the public set Labeled Faces in the Wild: 45 people with 10 to 15 photos each, and 200 people with one photo.

| What | Result |
|---|---|
| Photos where a face was found | 831 of 831 |
| Faces put with the wrong person | 3 of 831 |
| People with 10 or more photos kept in one group | 43 of 45. The other two were split in two |
| Time for the face stage | 28 s at the automatic pace, 51 s at cool, 19 s at full speed |
| A second run with nothing new | 0.4 s, and no file changed its people |
| A new photo and a video of people already known | Joined the right people |

The limits in `faces.rs` (`LIMITS`) come from this folder. Join at 0.38 mixed up 29 faces. Join at 0.50 mixed up 2 but split four people. These are clear press photos of adults. **Not tested:** family photos, children, side views, crowds, and any machine other than this Mac.

## Measured speeds

Seconds per photo, from `filterassist-cli speed <model>` (one test picture) and from real runs (the middle value of the photos in the run). Add a row for every new machine.

| Machine | Model | Speed check | Real run |
|---|---|---|---|
| MacBook Pro M3 Max, 64 GB | Qwen3.5 4B | 5.3 s | Not run |
| MacBook Pro M3 Max, 64 GB | Qwen3.5 2B | 2.2 s | 2.9 s (4 photos) |

The recommendation steps down to a lighter model when the measured figure is above 8 seconds per photo (`QUICK_SECONDS` in `crates/core/src/models.rs`). That limit is a first guess. It has not been seen to trigger on a real machine yet.

## First ten minutes on any machine

1. Download the installer for the machine from the latest release and open it. On macOS approve it under System Settings, Privacy & Security, Open Anyway. On Windows choose More info, Run anyway.
2. Download `filterassist-cli` for the machine from the same release and run `filterassist-cli doctor`. Save the output; it records the processor, memory, heat reading, power state and what is installed.
3. In the app, open Settings, download the recommended model, and note how long it takes and whether pausing and continuing works. When the download ends the app times one photo. Note the "seconds per photo" figure it shows, whether the recommended model changed afterwards, and whether the reason under it reads true for the machine.
4. Open a small real folder (20 to 50 files, including RAW and a video if possible). Note how long thumbnails take.
5. Press Describe all. Watch the top of the window for pacing messages.
6. Open `INDEX.md` in the folder and read five descriptions against the actual images.

## Windows specifics

- **Which graphics path ran.** `doctor` shows the build (`vulkan`, `cuda` or `cpu`). If descriptions are wrong or garbled on Vulkan, switch Processor to CPU only in Settings, Advanced, and compare. A known upstream report describes wrong image descriptions on some Vulkan drivers.
- **Fallback.** If the first Describe takes long to start and then works, the GPU build probably failed and the CPU build was fetched. Check `doctor` afterwards; a `llama-…-cpu` folder appears in the data folder's `tools`.
- **Helper downloads.** `exiftool` for Windows comes from SourceForge, which can be slow. Note if it stalls.
- **No heat reading.** `doctor` will say heat is not available. Pacing then relies on the model's speed. On a long run, check whether "Resting: the model is slowing down" appears when the fans are loud.
- **Portable build.** It needs Microsoft's WebView2 runtime, present on Windows 11.
- **Paths.** Try a folder with spaces and non-English characters in its name.

## Larger Mac specifics

- Run the full comparison there, not on the small laptop: the same folder with Qwen3.5 2B, Qwen3.5 4B and Gemma 4 E4B. Use `filterassist-cli index <folder> --model <id> --redo --pace fast` and note the total time each prints.
- Then run a long job (several hundred files) on `--pace auto` and watch for the heat messages.

## Tuning the pacing

The thresholds in `crates/core/src/pace.rs` are first guesses. Useful observations:

- Did the machine get uncomfortably hot or loud in automatic mode? At what point in the run?
- Did it rest when it clearly did not need to?
- With `doctor` run in a second terminal during a hot run, what did the heat reading say?

## Reporting a problem

Include the `doctor` output, the model used, the pace mode, roughly how many files and of what kind, and the message at the top of the window. For a wrong description, include the file's entry from `index.jsonl`.
