from __future__ import annotations

# Only the AI stem-separation tasks live here. Conversion, compression,
# normalisation, enhancement and audio extraction are covered by the hub's
# built-in Convert Anything and Video Toolkit apps.
TASK_EXTRACT_VOICE = "extract_voice"
TASK_EXTRACT_BGM = "extract_bgm"

TASK_LABELS = {
    TASK_EXTRACT_VOICE: "Extract Voice (AI)",
    TASK_EXTRACT_BGM: "Extract BGM (AI)",
}

SEPARATOR_MODELS = [
    "model_bs_roformer_ep_317_sdr_12.9755.ckpt",
    "UVR_MDXNET_KARA_2.onnx",
    "htdemucs_ft.yaml",
]
SEPARATOR_OUTPUT_FORMATS = ["wav", "flac", "mp3", "m4a"]
SEPARATOR_STEM_MODES = ["Selected stem only", "All model stems"]


def export_formats_for_task(task_type: str) -> list[str]:
    if task_type in TASK_LABELS:
        return SEPARATOR_OUTPUT_FORMATS
    return []
