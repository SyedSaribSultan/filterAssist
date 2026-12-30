# filterAssist

Turn a folder of photos and videos into something an AI agent can read.

filterAssist runs a small vision model on your own computer. It looks at every file in a folder, reads the technical details, writes a description of what each one shows, and saves the result as plain files next to your media. You get a fast viewer to browse and search the shoot, and an agent such as Claude gets an index it can read instead of opening hundreds of images.

No account. No cloud. Nothing leaves your machine.

## Download

Get the latest build for your computer from the [Releases page](../../releases). The app itself is only a few megabytes.

| Computer | File |
|---|---|
| Mac (Apple Silicon) | `filterAssist_…_aarch64.dmg` |
| Mac (Intel) | `filterAssist_…_x64.dmg` |
| Windows | `filterAssist_…_x64-setup.exe` (installer) or `filterAssist-portable-windows-x64.exe` (no install) |
| Windows on ARM | `filterAssist_…_arm64-setup.exe` |
| Linux | `filterAssist_…_amd64.AppImage` or `.deb` |

The builds are not signed yet, so the first launch needs one extra step:

- **Mac:** open the app, dismiss the warning, then go to System Settings → Privacy & Security and click **Open Anyway**.
- **Windows:** on the SmartScreen warning click **More info → Run anyway**.

Windows 10 machines that have never installed Microsoft's WebView2 runtime get it automatically from the installer; the portable build needs it to be present already (Windows 11 always has it).

## How it works

1. **Choose a folder.** Thumbnails and file details appear within seconds. The folder's name at the top is a menu: open another folder, go back to an earlier one, or look for new files. **Home** lists all your folders, and work goes on while you are there.
2. **Download a model** under Settings. The app recommends one for your computer and says why.
3. **Describe all.** The model works through the folder in the background. You can stop and continue at any time; finished work is kept.

**People are grouped by face, without names.** Every face in the folder is compared with every other, and the same face in two files becomes one person: "Person 1", "Person 2". A row of faces sits above the pictures and fills while the folder is looked through. Press one to see only that person's files. You can give a person a name, or leave them as a number. If one person was split into two, "Same person as…" joins them. This needs no describing model and starts by itself when a folder opens. It can be switched off under Settings.

On first use the app downloads three helper programs (about 60–120 MB in total): the llama.cpp runtime, ffmpeg and exiftool. The two face models are another 39 MB.

## What it writes into your folder

| File | What it is |
|---|---|
| `INDEX.md` | An overview of the shoot and one entry per file: facts, who is in it, and a description. Give this to an agent first. |
| `index.jsonl` | The same records as one JSON object per line, with tags, visible text, shot type, setting, lighting, colours, people count, who is in it (`who`) and full metadata. Easy to grep. |
| `.filterassist/` | The app's database and thumbnails. Safe to delete; it will be rebuilt. |

The index lives inside the folder, so it travels with the drive. Renamed and moved files keep their descriptions; changed files are redone; unchanged files are never processed twice.

To hand a shoot to an agent, press **Copy for agent** and paste the result into your conversation.

## Formats

- **Photos:** JPEG, PNG, WebP, TIFF, HEIC/HEIF, AVIF, PSD, GIF, BMP, JPEG 2000, EXR and more.
- **RAW:** Canon, Nikon, Sony, Fujifilm, Olympus/OM, Panasonic, Pentax, Leica, Hasselblad, Phase One, DNG and others. The app uses the preview the camera embeds in the RAW file.
- **Video:** MP4, MOV, MKV, WebM, AVI, MXF, MTS and other formats ffmpeg can decode. Several frames are sampled across each clip and described together.
- **Not yet:** Blackmagic RAW (`.braw`) and RED (`.r3d`) get file details only, because decoding them needs the camera makers' own software kits.

## Models

All curated models are Apache-2.0 licensed and run through llama.cpp.

| Model | Download | Suits |
|---|---|---|
| SmolVLM2 500M | 0.5 GB | Very old or low-memory machines; short captions |
| Qwen3.5 0.8B | 1.0 GB | 4–8 GB memory |
| Qwen3.5 2B | 2.0 GB | 8 GB memory; lightest model with properly detailed descriptions |
| Qwen3.5 4B | 3.4 GB | 12 GB memory and up; the largest model the app recommends |
| Gemma 4 E2B | 3.4 GB | 8 GB memory; an alternative to Qwen |
| Gemma 4 E4B | 5.2 GB | 16 GB memory and up |

**The recommendation adapts to your computer.** It starts as the largest of the three quick Qwen models that fits the computer's memory, and never goes above Qwen3.5 4B: describing a folder needs pace more than polish. After a download the app times the model on one test picture, and every describe run updates that figure with its real pace. If a model turns out slow on your computer (more than 8 seconds per photo), the recommendation moves to a lighter one and says so. The measured time is shown next to each model.

You can also paste any Hugging Face repository that holds GGUF files with a vision projector, or point the app at a server you already run (Ollama, LM Studio, or anything that speaks the OpenAI chat API).

**Automatic pacing** keeps long runs from overheating the computer. The app watches the system's heat level where one is available, whether it is on battery, and the model's own speed, and rests between files when needed, telling you why at the top of the window. You can switch to *Cool and quiet* (always rests) or *Full speed* (never rests, so the computer may get hot and loud). No administrator rights are needed.

Graphics acceleration: Metal on Mac; Vulkan on Windows and Linux with an automatic fall back to CPU; On Windows and Linux, NVIDIA CUDA is an option under Settings, Advanced.

## Command line

The same engine ships as a single small program, `filterassist-cli`, for scripts and agents. Download it from the release, or build it yourself:

```
filterassist-cli models                  # list models
filterassist-cli pull qwen3.5-4b         # download one
filterassist-cli speed qwen3.5-4b        # time a downloaded model on this machine
filterassist-cli index /path/to/folder   # index a folder
filterassist-cli people /path/to/folder  # list the people found by face, with their numbers
filterassist-cli name /path/to/folder 7 Sara    # give person 7 a name
filterassist-cli same /path/to/folder 9 7       # person 9 and person 7 are one
```

Options for `index`: `--no-describe` (facts, thumbnails and people only), `--no-faces`, `--model <id>`, `--pace auto|cool|fast`, `--redo`.

`filterassist-cli doctor` prints what the machine reports (processor, memory, heat reading, power, installed models), which is the first thing to include in a bug report.

## Develop

Requires [Rust](https://rustup.rs) and Node.js 22 or newer. Linux also needs the WebKitGTK development packages listed in `.github/workflows/build.yml`.

```
npm install
npm run dev        # run the app with live reload
npm run build      # build an installer for this computer into target/release/bundle
cargo test -p filterassist-core
cargo run -p filterassist-cli -- index /path/to/folder
```

Every push to `main` and every pull request builds Mac, Windows and Linux packages in GitHub Actions; find them under the run's **Artifacts**. Pushing a tag such as `v0.2.0` also attaches them to a release.

Layout:

- `crates/core`: the engine (Rust, no interface code).
- `crates/cli`: the command-line tool.
- `src-tauri`: the desktop shell (Tauri 2).
- `ui`: the interface (React).

How it works and why is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). What has been tested on which machine, and the checklist for a new one, is in [docs/TESTING.md](docs/TESTING.md).

Set `FILTERASSIST_HOME` to keep models and helper programs somewhere other than the default per-user application folder, for example on an external drive.

## Licence

MIT. The helper programs and models are downloaded from their own publishers under their own licences (llama.cpp MIT, ffmpeg LGPL/GPL, exiftool Artistic/GPL, vision models Apache-2.0, the face models from OpenCV Zoo: YuNet MIT and SFace Apache-2.0).
