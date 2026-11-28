from __future__ import annotations

import base64
import json
import os
import subprocess
import threading
from pathlib import Path
from typing import Any, Callable, Optional

from utils.i18n import t
from features.video import ytdlp_runtime
from features.video.youtube_downloader_state import DownloadItem, YoutubeDownloaderState

# Progress lines are printed with this prefix so they can be told apart from yt-dlp's
# other output on the same stream.
PROGRESS_PREFIX = "[ctxprogress]"

# ── quality mapping ──
QUALITY_MAP = {
    "Best Video+Audio": "bestvideo+bestaudio/best",
    "4K (2160p)": "bestvideo[height<=2160]+bestaudio/best[height<=2160]",
    "1080p": "bestvideo[height<=1080]+bestaudio/best[height<=1080]",
    "720p": "bestvideo[height<=720]+bestaudio/best[height<=720]",
    "Audio Only (MP3)": "__audio_mp3__",
    "Audio Only (M4A)": "__audio_m4a__",
}


class YoutubeDownloaderService:
    def __init__(self, engine: ytdlp_runtime.Engine | None = None) -> None:
        self.state = YoutubeDownloaderState()
        self.engine = engine or ytdlp_runtime.Engine()
        self._history_lock = threading.Lock()
        self._load_initial_settings()
        self._workflow_names = list(QUALITY_MAP.keys())

    def _load_initial_settings(self) -> None:
        # Simplified settings loading for the service class
        self.state.output_options.output_dir = Path.home() / "Downloads"
        # We could load from settings.json if needed, but keeping it simple for now
        self.state.parameter_values["quality"] = "Best Video+Audio"
        self.state.parameter_values["subs"] = False

    def get_workflow_names(self) -> list[str]:
        return self._workflow_names

    def select_workflow(self, name: str) -> None:
        self.state.workflow_name = name
        self.state.parameter_values["quality"] = name

    def get_ui_definition(self) -> list[dict[str, Any]]:
        return [
            {
                "key": "quality",
                "label": t("youtube_downloader.format_label", "Format"),
                "type": "choice",
                "options": list(QUALITY_MAP.keys()),
                "default": "Best Video+Audio"
            },
            {
                "key": "subs",
                "label": t("youtube_downloader.subs", "Subtitles"),
                "type": "bool",
                "default": False
            }
        ]

    def update_parameter(self, key: str, value: Any) -> None:
        self.state.parameter_values[key] = value
        if key == "quality":
            self.state.workflow_name = value

    def update_output_options(
        self,
        output_dir: str,
        file_prefix: str,
        open_folder_after_run: bool,
        export_session_json: bool,
    ) -> None:
        self.state.output_options.output_dir = Path(output_dir)
        self.state.output_options.file_prefix = file_prefix.strip() or "yt_dl"
        self.state.output_options.open_folder_after_run = open_folder_after_run
        self.state.output_options.export_session_json = export_session_json

    # ── yt-dlp process ──
    def _base_args(self) -> list[str]:
        engine = self.engine.ensure()
        args = [str(engine.ytdlp), "--ignore-config", "--no-warnings"]
        if engine.deno is not None:
            args += ["--js-runtimes", f"deno:{engine.deno}"]
        ffmpeg = ytdlp_runtime.ffmpeg_location()
        if ffmpeg:
            args += ["--ffmpeg-location", ffmpeg]
        return args

    def analyze_url(self, url: str) -> dict:
        # --flat-playlist keeps a playlist link quick to inspect; downloading the same link
        # still fetches every entry.
        args = self._base_args() + ["--dump-single-json", "--flat-playlist", "--", url]
        result = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", errors="replace",
                                timeout=180, creationflags=ytdlp_runtime.CREATE_NO_WINDOW,
                                env=ytdlp_runtime.child_environment())
        if result.returncode != 0:
            raise RuntimeError(_error_line(result.stderr) or f"yt-dlp exited with {result.returncode}")
        try:
            info = json.loads(result.stdout)
        except ValueError as exc:
            raise RuntimeError("yt-dlp returned output that is not JSON.") from exc

        self.state.video_info = info
        self.state.url = url
        return info

    def fetch_thumbnail_base64(self, url: str) -> Optional[str]:
        try:
            import urllib.request
            from io import BytesIO
            from PIL import Image

            with urllib.request.urlopen(url) as u:
                raw = u.read()
            img = Image.open(BytesIO(raw))
            img.thumbnail((160, 90))
            buf = BytesIO()
            img.save(buf, format="JPEG")
            b64 = base64.b64encode(buf.getvalue()).decode()
            self.state.thumbnail_b64 = b64
            return b64
        except Exception:
            return None

    def add_to_queue(self) -> Optional[DownloadItem]:
        if not self.state.video_info:
            return None
        
        info = self.state.video_info
        item = DownloadItem(
            id=self.state.download_counter,
            title=info.get("title") or "Unknown Title",
            webpage_url=info.get("webpage_url") or info.get("original_url") or "",
            quality=self.state.parameter_values.get("quality", "Best Video+Audio"),
            subs=bool(self.state.parameter_values.get("subs", False)),
            path=str(self.state.output_options.output_dir),
        )
        self.state.download_counter += 1
        self.state.downloads.append(item)
        return item

    def run_workflow(self) -> tuple[bool, str, Path | None]:
        # Implementation of the download loop for the worker thread
        if not self.state.downloads and self.state.video_info:
            # If nothing in queue but we have info, add it first
            self.add_to_queue()
            
        if not self.state.downloads:
            return False, "No items in queue.", None

        if self.state.is_queue_running:
            return True, "Queue is already running.", None

        return True, "Starting downloads...", None

    def build_download_args(self, item: DownloadItem) -> list[str]:
        """yt-dlp options for one queue item (without the executable and shared options)."""
        args = [
            "--newline",
            "--progress-template", f"download:{PROGRESS_PREFIX}%(progress._percent_str)s",
            "-o", str(Path(item.path) / "%(title)s.%(ext)s"),
        ]
        fmt = QUALITY_MAP.get(item.quality, "bestvideo+bestaudio/best")
        if fmt == "__audio_mp3__":
            args += ["-f", "bestaudio/best", "-x", "--audio-format", "mp3"]
        elif fmt == "__audio_m4a__":
            args += ["-f", "bestaudio/best", "-x", "--audio-format", "m4a"]
        else:
            args += ["-f", fmt]
        if item.subs:
            # Uploaded subtitles first; auto-generated ones when there are none.
            args += ["--write-subs", "--write-auto-subs", "--sub-langs", "en.*,ko.*"]
        return args

    def download_item(self, item: DownloadItem, progress_hook: Callable) -> bool:
        args = self._base_args() + self.build_download_args(item) + ["--", item.webpage_url]
        proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                text=True, encoding="utf-8", errors="replace",
                                creationflags=ytdlp_runtime.CREATE_NO_WINDOW,
                                env=ytdlp_runtime.child_environment())
        errors: list[str] = []
        assert proc.stdout is not None
        for raw in proc.stdout:
            line = raw.strip()
            if line.startswith(PROGRESS_PREFIX):
                progress_hook({"status": "downloading", "_percent_str": line[len(PROGRESS_PREFIX):].strip()})
            elif line.startswith("ERROR:"):
                errors.append(line)
        code = proc.wait()
        if code != 0:
            raise RuntimeError(errors[-1] if errors else f"yt-dlp exited with {code}")
        return True

    def reveal_output_dir(self) -> None:
        path = self.state.output_options.output_dir
        path.mkdir(parents=True, exist_ok=True)
        if os.name == "nt":
            os.startfile(path)
            
    def prepare_engine(self, progress: Optional[Callable[[str], None]] = None) -> ytdlp_runtime.EngineState:
        """Install yt-dlp and Deno if missing, and let yt-dlp update itself once a day."""
        return self.engine.prepare(progress)


def _error_line(stderr: str) -> str:
    lines = [l.strip() for l in (stderr or "").splitlines() if l.strip()]
    errors = [l for l in lines if l.startswith("ERROR:")]
    return (errors or lines or [""])[-1]
