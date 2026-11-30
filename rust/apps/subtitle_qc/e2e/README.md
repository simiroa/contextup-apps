# subtitle_qc end-to-end tools (not part of the build or the package)

Run with temp folders only. The scripts stub file dialogs and Explorer and stop if the stub fails.

```powershell
./make-clips.ps1 -OutDir <temp>\clips                 # Windows TTS (Zira, Heami) + silent clips
./make-media.ps1 -Clips <temp>\clips -OutDir <temp>\media
node e2e.mjs <unzipped>\subtitle_qc.exe <temp>\run <temp>\media en     # or ko; 19 steps
node download.mjs <unzipped>\subtitle_qc.exe <temp>\dl <temp>\media    # cancel a model download, save on close
python score.py <temp>\clips\en.truth.json <spike output file>         # WER/CER
```

- Both drivers download the 31 MB tiny model into the temp cache on every run. To avoid that for
  e2e.mjs, copy `ggml-tiny-q5_1.bin` into `<work>\models\whisper.cpp\` in the script before launch.
- `e2e.mjs` needs Ollama with `llama3.2:1b`. It sets `FFMPEG_PATH` to the Chocolatey ffmpeg shim.
- `spike/` is the CLI used for the CPU/CUDA/Vulkan timings (rename `Cargo.toml.example` to
  `Cargo.toml` in a copy outside the repo; `main.rs` goes in `src/`).
