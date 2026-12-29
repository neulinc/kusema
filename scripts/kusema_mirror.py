# /// script
# requires-python = ">=3.10"
# dependencies = ["huggingface_hub[hf_xet]"]
# ///
"""
Publishes Kusema's model mirror to the `kusema` organization on Hugging Face.

Uploads each file byte for byte, so every size and SHA-256 Kusema pins still
holds, with a model card and the license files each license asks for. Then it
checks the Hub's record of each file, and downloads each one back from its
public URL and hashes the actual bytes.

Which files are hosted is decided here, and must match:
  - `KUSEMA_MIRRORS` in src-tauri/src/catalog/mod.rs (catalog models)
  - the `ModelSource::Url` entries in src-tauri/src/managers/model.rs (legacy)
  - `RUNTIME_MIRROR` and each platform's `Runtime` in
    src-tauri/src/tts/kokoro/assets.rs (ONNX Runtime for Kokoro voices: small
    per-platform zips of the library from Microsoft's official NuGet package,
    and the package itself)
  - src-tauri/src/local_ai/catalog.rs (the built-in local AI: llama.cpp's
    Windows Vulkan build and the GGUF models)

Run after `hf auth login` with write access to the organization. This uses the
stored login and never reads or prints the token. Safe to re-run: anything
already published and correct is left alone.

  python scripts/kusema_mirror.py [--tmpdir DIR] [--verify-only] [--local-ai] [--qwen9b FILE]

Keep --tmpdir off a nearly full drive: the legacy files pass through it (the
Hub's own cache is pointed there too).
"""
import argparse
import hashlib
import html
import json
import os
import re
import shutil
import sys
import tempfile
import urllib.request
from pathlib import Path

ORG = "kusema"
CHUNK = 8 * 1024 * 1024
ROOT = Path(__file__).resolve().parent.parent
CATALOG = ROOT / "src-tauri" / "src" / "catalog" / "catalog.json"

URLS = {
    "apache": "https://www.apache.org/licenses/LICENSE-2.0.txt",
    "cc-by": "https://creativecommons.org/licenses/by/4.0/legalcode.txt",
    "whisper": "https://raw.githubusercontent.com/openai/whisper/main/LICENSE",
    "whisper.cpp": "https://raw.githubusercontent.com/ggml-org/whisper.cpp/master/LICENSE",
    "nvidia": "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
    "openmdw": "https://openmdw.ai/license/1-1/",
}

# Files once served from Handy's own server. Sizes and hashes are what
# src-tauri/src/managers/model.rs pins (or, for size, what that server reported).
HANDY_BLOB = "https://blob.handy.computer"
WHISPER_GGML = {
    "ggml-small.bin": (487601967, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"),
    "whisper-medium-q4_1.bin": (491852915, "79283fc1f9fe12ca3248543fbd54b73292164d8df5a16e095e2bceeaaabddf57"),
    "ggml-large-v3-turbo.bin": (1624555275, "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"),
    "ggml-large-v3-q5_0.bin": (1081140203, "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1"),
}
BREEZE_GGML = {
    "breeze-asr-q5_k.bin": (1080732108, "8efbf0ce8a3f50fe332b7617da787fb81354b358c288b008d3bdef8359df64c6"),
}

# ONNX Runtime for Kokoro voices, from Microsoft's official NuGet package (nuget.org
# packages can't be changed once published). Kusema used to download the GitHub
# release zip; that URL answered 404 to Kusema's downloads in November 2026.
ORT_VERSION = "1.31.1"
ORT_PACKAGE = f"microsoft.ml.onnxruntime.{ORT_VERSION}.nupkg"
ORT_PACKAGE_FILE = (159626394, "6871ccbc97f3d5bdb4095a1dcec33aa78d56f6ed8de5980ef5fa1d9f2e7c679a")
ORT_NUGET = f"https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/{ORT_VERSION}/{ORT_PACKAGE}"
# What Kokoro downloads first: per platform, a small zip with only the runtime
# library (Kokoro loads nothing else: no execution providers, so no
# onnxruntime_providers_shared) plus Microsoft's LICENSE and ThirdPartyNotices.txt,
# copied byte for byte out of the package. Platform: (library inside the package,
# (zip size, zip SHA-256)). Rebuilt identically by slim_runtimes().
ORT_SLIM = {
    "win-x64": ("runtimes/win-x64/native/onnxruntime.dll", (6336551, "9bac539eadb05f6e11e25d90b404c60c734306924a82d8e98157d06fd574c9d7")),
    "win-arm64": ("runtimes/win-arm64/native/onnxruntime.dll", (6309517, "98e080b1b05cc493a6850b45a09f7af823c7da518afe86f9940183fd2cb03110")),
    "osx-arm64": ("runtimes/osx-arm64/native/libonnxruntime.dylib", (12514848, "0ea6c7909f0902085e8cc62285f48ee0bcd45da3fb7483652cade01b439aed7d")),
    "linux-x64": ("runtimes/linux-x64/native/libonnxruntime.so", (11128618, "1e6397b39dc5886e4c4160e86ec026d15000df19fdf1bc54db61e6365ead6418")),
    "linux-arm64": ("runtimes/linux-arm64/native/libonnxruntime.so", (10062535, "38461512dbda3d856f7da5ec17bb75f5dc3c5ececfa9ad66ab153c64d3907d65")),
}
ORT_NOTICES = ["LICENSE", "ThirdPartyNotices.txt"]


def slim_name(platform):
    return f"onnxruntime-{ORT_VERSION}-{platform}.zip"


ORT_FILES = {ORT_PACKAGE: ORT_PACKAGE_FILE, **{slim_name(p): pin for p, (_, pin) in ORT_SLIM.items()}}

# Catalog models hosted here: their default quant only, the file Kusema downloads.
CATALOG_MODELS = {
    "parakeet-unified-en-0.6b": {
        "authors": "NVIDIA",
        "license": "nvidia",
    },
    "parakeet-tdt-0.6b-v3": {
        "authors": "NVIDIA",
        "license": "cc-by",
    },
    "nemotron-3.5-asr-streaming-0.6b": {
        "authors": "NVIDIA",
        "license": "openmdw",
    },
    "canary-180m-flash": {
        "authors": "NVIDIA",
        "license": "cc-by",
    },
}

LICENSE_META = {
    "nvidia": ("license: other\nlicense_name: nvidia-open-model-license\n"
               f"license_link: {URLS['nvidia']}", "NVIDIA Open Model License"),
    "cc-by": ("license: cc-by-4.0", "Creative Commons Attribution 4.0 International (CC-BY-4.0)"),
    "openmdw": (f"license: other\nlicense_name: openmdw-1.1\nlicense_link: {URLS['openmdw']}", "OpenMDW License 1.1"),
    "mit": ("license: mit", "MIT"),
    "apache": ("license: apache-2.0", "Apache License 2.0"),
}
NOTICE_NVIDIA = "Licensed by NVIDIA Corporation under the NVIDIA Open Model License\n"

# Built-in local AI (src-tauri/src/local_ai/catalog.rs pins the same files).
# llama.cpp's official Windows Vulkan build, unmodified: Kusema unpacks only what
# llama-server needs and checks each file's hash before every start.
LLAMA_BUILD = "b13759"
LLAMA_COMMIT = "fb64e154a6a6a0615c3520a5c24559a80794fd2d"
LLAMA_ZIP = f"llama-{LLAMA_BUILD}-bin-win-vulkan-x64.zip"
LLAMA_FILES = {LLAMA_ZIP: (31213082, "fd87831806e9cfb0287c46d0d923fd31fc040abbc57b0e3c72177a800963d8b8")}
LLAMA_URL = f"https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_BUILD}/{LLAMA_ZIP}"
LLAMA_LICENSE = f"https://raw.githubusercontent.com/ggml-org/llama.cpp/{LLAMA_COMMIT}/LICENSE"

# GGUF models. "source" is (repo, revision) for an unmodified copy, or None for
# a file Kusema built itself (the 9B: see QWEN9B_RECIPE).
LOCAL_AI_MODELS = {
    "Qwen3.5-4B-GGUF": {
        "file": "Qwen3.5-4B-Q4_K_M.gguf",
        "pin": (3032091584, "217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14"),
        "source": ("ggml-org/Qwen3.5-4B-GGUF", "8d43d974efc48399cb58957ad49c8b26bf5a109c"),
        "base": "Qwen/Qwen3.5-4B",
        "authors": "the Qwen team (Alibaba Cloud)",
    },
    "Qwen3.5-9B-GGUF": {
        "file": "Qwen3.5-9B-Q4_K_M.gguf",
        "pin": (5832000192, "da5a9208a944a08b8fa75dd177c83356f52bbb7125d9e901ac0aa82ccd38c1fd"),
        "source": None,
        "base": "Qwen/Qwen3.5-9B",
        "authors": "the Qwen team (Alibaba Cloud)",
    },
    "Qwen3.6-35B-A3B-GGUF": {
        "file": "Qwen3.6-35B-A3B-Q4_K_M.gguf",
        "pin": (20542732576, "f4ffe03c9139e6a905a5d346f77d9fabdd179367c3280dfd005d1e75ca5ed8c8"),
        "source": ("ggml-org/Qwen3.6-35B-A3B-GGUF", "52f9f9b8052fb9c8b69bba4a95eda0f319ac3d2a"),
        "base": "Qwen/Qwen3.6-35B-A3B",
        "authors": "the Qwen team (Alibaba Cloud)",
    },
    "Ministral-3-8B-Instruct-2512-GGUF": {
        "file": "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf",
        "pin": (5198911904, "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761"),
        "source": ("mistralai/Ministral-3-8B-Instruct-2512-GGUF", "0102285ad796bd99af90f58de616092e5630e970"),
        "base": "mistralai/Ministral-3-8B-Instruct-2512",
        "authors": "Mistral AI",
    },
}
QWEN9B_REVISION = "c202236235762e1c871ad0ccb60c8ee5ba337b9a"
QWEN9B_RECIPE = f"""Kusema quantized this file itself from Qwen's own weights, so it can be rebuilt and
checked by anyone:

- **Source:** [Qwen/Qwen3.5-9B](https://huggingface.co/Qwen/Qwen3.5-9B) at revision
  `{QWEN9B_REVISION}` (Apache-2.0). Each safetensors file was checked against the Hub's SHA-256.
- **Tools:** llama.cpp `{LLAMA_BUILD}` (commit `{LLAMA_COMMIT}`), Python 3.14.3, torch 2.11.0+cpu,
  transformers 4.57.6.
- **Commands:**

  ```
  python convert_hf_to_gguf.py Qwen3.5-9B --outtype f32 --outfile Qwen3.5-9B-F32.gguf
  llama-quantize Qwen3.5-9B-F32.gguf Qwen3.5-9B-Q4_K_M.gguf Q4_K_M
  ```

  F32 rather than BF16 only because the converter's BF16 path ran out of memory on the build
  computer; BF16 to F32 is exact, so the result is the same. No importance matrix is used.
- **Result:** two separate runs gave byte-identical files with the SHA-256 below. Text only: the
  image part of Qwen3.5 isn't included.
"""
MIRROR_NOTE = (
    "**This is a mirror for [Kusema](https://github.com/neulinc/kusema), a Windows dictation app.** "
    "The file is an unmodified copy, so its size and SHA-256 match what Kusema checks after every "
    "download. Kusema's authors did not create or train this model and are not affiliated with or "
    "endorsed by its authors. Use the original source below unless you need this copy."
)


def say(message):
    print(message, flush=True)


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 kusema-mirror"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read().decode("utf-8", "replace")


def page_text(url):
    """The readable text of a web page holding a license."""
    text = re.sub(r"<(script|style).*?</\1>", " ", fetch(url), flags=re.S)
    text = re.sub(r"<!--.*?-->", " ", text, flags=re.S)
    text = html.unescape(re.sub(r"<[^>]+>", " ", text))
    lines = (re.sub(r"[ \t\r\f]+", " ", line).strip() for line in text.splitlines())
    return "\n".join(line for line in lines if line)


def between(text, start, end):
    """The part of `text` from `start` through the line holding `end`."""
    first = text.index(start)
    last = text.index(end, first)
    last = text.find("\n", last)
    return text[first:last].strip() + "\n"


def license_files(kind):
    """The files a repo needs under this license."""
    if kind == "apache":
        return {"LICENSE": fetch(URLS["apache"])}
    if kind == "cc-by":
        return {"LICENSE": fetch(URLS["cc-by"])}
    if kind == "mit":
        return {"LICENSE": f"OpenAI Whisper:\n\n{fetch(URLS['whisper'])}\n\nwhisper.cpp (GGML format):\n\n{fetch(URLS['whisper.cpp'])}"}
    if kind == "nvidia":
        agreement = between(page_text(URLS["nvidia"]), "NVIDIA Open Model License Agreement", "Version Release Date")
        return {"LICENSE": f"Source: {URLS['nvidia']}\n\n{agreement}", "NOTICE": NOTICE_NVIDIA}
    if kind == "openmdw":
        agreement = between(page_text(URLS["openmdw"]), "OpenMDW License Agreement, version 1.1", "OUT OF OR IN CONNECTION")
        return {"LICENSE": f"Source: {URLS['openmdw']}\n\n{agreement}"}
    raise ValueError(kind)


def file_table(files):
    rows = "\n".join(f"| `{name}` | {size:,} | `{sha}` |" for name, (size, sha) in files.items())
    return f"| File | Bytes | SHA-256 |\n| --- | --- | --- |\n{rows}\n"


def card_for_catalog(model, kind, authors, name, entry):
    base = entry["base"]
    meta, license_name = LICENSE_META[kind]
    extra = ""
    if kind == "nvidia":
        extra = (
            "\nThis repo includes a copy of the agreement (`LICENSE`) and the required attribution "
            "(`NOTICE`): Licensed by NVIDIA Corporation under the NVIDIA Open Model License.\n"
        )
    return f"""---
{meta}
base_model: {base}
base_model_relation: quantized
library_name: transcribe.cpp
pipeline_tag: automatic-speech-recognition
tags:
  - gguf
  - transcribe.cpp
  - mirror
---

# {name}

{MIRROR_NOTE}

## Source and attribution

- **Original model:** [{base}](https://huggingface.co/{base}), by {authors}.
- **License:** {license_name}.{extra}
- **Changes from the original:** converted to GGUF and quantized by the transcribe.cpp project, as
  [{entry['repo']}](https://huggingface.co/{entry['repo']}) at revision `{entry['revision']}`. This
  repo changes nothing further, and hosts only the one file Kusema downloads.
- **Runtime:** [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp).

See the original model's page for its intended uses, limitations and benchmarks.

## File

{file_table(entry['files'])}"""


def card_for_whisper(files):
    meta, license_name = LICENSE_META["mit"]
    return f"""---
{meta}
library_name: whisper.cpp
pipeline_tag: automatic-speech-recognition
tags:
  - ggml
  - whisper
  - mirror
---

# Whisper (GGML)

{MIRROR_NOTE}

## Source and attribution

- **Original model:** [Whisper](https://github.com/openai/whisper), by OpenAI (Radford et al.,
  "Robust Speech Recognition via Large-Scale Weak Supervision").
- **License:** {license_name}. Copyright OpenAI; the GGML format and tools are copyright the ggml
  authors. Both notices are in `LICENSE`.
- **Changes from the original:** converted to the GGML format of
  [whisper.cpp](https://github.com/ggml-org/whisper.cpp), and some quantized (`q4_1`, `q5_0`). Copied
  from the files Handy distributed, which Kusema is based on.

## Files

{file_table(files)}"""


def card_for_breeze(files):
    meta, license_name = LICENSE_META["apache"]
    return f"""---
{meta}
base_model: MediaTek-Research/Breeze-ASR-25
base_model_relation: quantized
library_name: whisper.cpp
pipeline_tag: automatic-speech-recognition
tags:
  - ggml
  - mirror
---

# Breeze ASR 25 (GGML)

{MIRROR_NOTE}

## Source and attribution

- **Original model:** [MediaTek-Research/Breeze-ASR-25](https://huggingface.co/MediaTek-Research/Breeze-ASR-25),
  by MediaTek Research.
- **License:** {license_name}. A copy is in `LICENSE`.
- **Changes from the original:** converted to the GGML format of
  [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and quantized (`q5_k`). Copied from the file
  Handy distributed, which Kusema is based on.

## Files

{file_table(files)}"""


def card_for_runtime(files):
    return f"""---
license: mit
library_name: onnxruntime
tags:
  - onnxruntime
  - mirror
---

# ONNX Runtime {ORT_VERSION}

**This is a mirror for [Kusema](https://github.com/neulinc/kusema), a Windows dictation app.** The
files come from Microsoft's official NuGet package, unmodified, and their sizes and SHA-256s match
what Kusema checks after every download. Kusema's authors did not create this software and are not
affiliated with or endorsed by Microsoft. Use the original source below unless you need this copy.

## Source and attribution

- **Original:** [Microsoft.ML.OnnxRuntime {ORT_VERSION}](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime/{ORT_VERSION})
  on nuget.org, published by Microsoft ([onnxruntime.ai](https://onnxruntime.ai)).
- **License:** MIT, copyright Microsoft Corporation. `LICENSE` and `ThirdPartyNotices.txt` here, and
  in every zip, are the copies inside the package.
- **`{ORT_PACKAGE}`:** the package itself, unmodified.
- **`onnxruntime-{ORT_VERSION}-<platform>.zip`:** for a smaller download, each holds one platform's
  native library from the package (for example `runtimes/win-x64/native/onnxruntime.dll`, saved as
  `onnxruntime.dll`), byte for byte, with `LICENSE` and `ThirdPartyNotices.txt`. The Windows DLLs
  keep Microsoft's Authenticode signature. Kusema uses the library to run its Kokoro voices.

## Files

{file_table(files)}"""


def card_for_llama(files):
    return f"""---
license: mit
library_name: llama.cpp
tags:
  - llama.cpp
  - mirror
---

# llama.cpp {LLAMA_BUILD}, Windows x64 (Vulkan)

**This is a mirror for [Kusema](https://github.com/neulinc/kusema), a Windows dictation app.** The
zip is an unmodified copy of llama.cpp's official release, so its size and SHA-256 match what Kusema
checks after every download. Kusema's authors did not create this software and are not affiliated
with or endorsed by its authors. Use the original source below unless you need this copy.

## Source and attribution

- **Original:** [{LLAMA_ZIP}](https://github.com/ggml-org/llama.cpp/releases/tag/{LLAMA_BUILD}),
  built by llama.cpp's own release workflow from commit
  [`{LLAMA_COMMIT}`](https://github.com/ggml-org/llama.cpp/commit/{LLAMA_COMMIT}).
- **License:** MIT, copyright the ggml authors (`LICENSE` here). The zip also holds LLVM's OpenMP
  runtime (`libomp.dll`) with its own license, `LICENSE-LLVM-OpenMP` (Apache-2.0 with LLVM
  exceptions).
- Kusema unpacks only `llama-server.exe` and the libraries it loads, runs it on 127.0.0.1 only, and
  checks every unpacked file's SHA-256 before each start.

## Files

{file_table(files)}"""


def card_for_local_ai(repo_name, info):
    size, sha = info["pin"]
    files = {info["file"]: (size, sha)}
    if info["source"]:
        repo, revision = info["source"]
        origin = (
            f"{MIRROR_NOTE}\n\n## Source and attribution\n\n"
            f"- **Original:** [{repo}](https://huggingface.co/{repo}/tree/{revision}) at revision "
            f"`{revision}`, unmodified.\n"
            f"- **Model:** [{info['base']}](https://huggingface.co/{info['base']}) by {info['authors']}.\n"
            "- **License:** Apache License 2.0 (`LICENSE` here).\n"
        )
    else:
        origin = (
            "**This is a quantization made for [Kusema](https://github.com/neulinc/kusema), a Windows "
            "dictation app.** Kusema's authors did not create or train this model and are not affiliated "
            "with or endorsed by its authors.\n\n## Source and attribution\n\n"
            f"- **Model:** [{info['base']}](https://huggingface.co/{info['base']}) by {info['authors']}.\n"
            "- **License:** Apache License 2.0 (`LICENSE` here), the model's own license.\n\n"
            f"## How this file was made\n\n{QWEN9B_RECIPE}"
        )
    return f"""---
license: apache-2.0
base_model: {info['base']}
base_model_relation: quantized
library_name: gguf
pipeline_tag: text-generation
tags:
  - gguf
  - llama.cpp
  - mirror
---

# {repo_name}

{origin}
Kusema runs it with llama.cpp on the user's own computer, for dictation cleanup, meeting notes and
questions. Outputs are drafts for the user to check.

## Files

{file_table(files)}"""


def local_ai_plans(qwen9b_path):
    yield {
        "repo": f"{ORG}/llama-cpp-runtime",
        "files": LLAMA_FILES,
        "card": card_for_llama(LLAMA_FILES),
        "licenses": {"LICENSE": fetch(LLAMA_LICENSE)},
        "source": lambda name: {"kind": "url", "url": LLAMA_URL},
    }
    for repo_name, info in LOCAL_AI_MODELS.items():
        if info["source"]:
            repo, revision = info["source"]
            source = lambda name, r=repo, v=revision: {
                "kind": "copy",
                "hf": f"hf://{r}@{v}/{name}",
                "url": f"https://huggingface.co/{r}/resolve/{v}/{name}",
            }
        else:
            def source(name, p=qwen9b_path):
                if not p:
                    raise SystemExit(f"{name}: not on the Hub yet; pass --qwen9b with the file built by the recipe")
                return {"kind": "local", "path": Path(p)}
        yield {
            "repo": f"{ORG}/{repo_name}",
            "files": {info["file"]: info["pin"]},
            "card": card_for_local_ai(repo_name, info),
            "licenses": license_files("apache"),
            "source": source,
        }


def runtime_package(tmp):
    """The NuGet package, downloaded once and checked against the pinned hash."""
    size, sha = ORT_FILES[ORT_PACKAGE]
    path = Path(tmp) / "runtime" / ORT_PACKAGE
    path.parent.mkdir(parents=True, exist_ok=True)
    if not (path.exists() and path.stat().st_size == size and sha256_of(path) == sha):
        say(f"  downloading {ORT_NUGET}")
        download_to(ORT_NUGET, path)
        if path.stat().st_size != size or sha256_of(path) != sha:
            path.unlink()
            raise SystemExit(f"{ORT_PACKAGE}: nuget.org's copy doesn't match the pinned hash")
    return path


def runtime_notices(path):
    import zipfile

    with zipfile.ZipFile(path) as package:
        return {name: package.read(name).decode("utf-8") for name in ORT_NOTICES}


def slim_runtimes(tmp, package):
    """The small per-platform zips, built from the verified package. Fixed
    timestamps, order and compression, so a rebuild gives the same bytes."""
    import zipfile

    out = {}
    with zipfile.ZipFile(package) as source:
        for platform, (member, _) in ORT_SLIM.items():
            path = Path(tmp) / "runtime" / slim_name(platform)
            with zipfile.ZipFile(path, "w") as slim:
                for name, data in [(member.rsplit("/", 1)[1], source.read(member))] + [(n, source.read(n)) for n in ORT_NOTICES]:
                    info = zipfile.ZipInfo(name, date_time=(2026, 10, 26, 0, 0, 0))
                    info.compress_type = zipfile.ZIP_DEFLATED
                    info.external_attr = 0o644 << 16
                    slim.writestr(info, data, compresslevel=9)
            out[slim_name(platform)] = path
    return out


def sha256_of(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(CHUNK), b""):
            digest.update(chunk)
    return digest.hexdigest()


def download_to(url, path):
    request = urllib.request.Request(url, headers={"User-Agent": "kusema-mirror"})
    with urllib.request.urlopen(request, timeout=120) as response, open(path, "wb") as out:
        shutil.copyfileobj(response, out, CHUNK)


def stream_hash(url):
    """Hash and length of what a public URL actually serves, without saving it."""
    digest = hashlib.sha256()
    length = 0
    request = urllib.request.Request(url, headers={"User-Agent": "kusema-mirror"})
    with urllib.request.urlopen(request, timeout=120) as response:
        for chunk in iter(lambda: response.read(CHUNK), b""):
            digest.update(chunk)
            length += len(chunk)
    return digest.hexdigest(), length


def on_hub(api, repo):
    """Files already published, by name, as (size, sha256)."""
    found = {}
    for item in api.list_repo_tree(repo, recursive=True):
        lfs = getattr(item, "lfs", None)
        if lfs is not None:
            found[item.path] = (item.size, lfs.sha256)
    return found


def publish_text(api, repo, files):
    from huggingface_hub import CommitOperationAdd

    operations = [
        CommitOperationAdd(path_in_repo=name, path_or_fileobj=text.encode("utf-8"))
        for name, text in files.items()
    ]
    api.create_commit(repo, operations, commit_message="Model card and license files")


def publish(api, plan, tmp, verify_only):
    repo = plan["repo"]
    say(f"\n=== {repo}")
    if not verify_only:
        api.create_repo(repo, repo_type="model", private=False, exist_ok=True)
        present = on_hub(api, repo)
        for name, (size, sha) in plan["files"].items():
            if present.get(name) == (size, sha):
                say(f"  {name}: already there")
                continue
            source = plan["source"](name)
            if source["kind"] == "local":
                local = Path(source["path"])
                if (local.stat().st_size, sha256_of(local)) != (size, sha):
                    raise SystemExit(f"{name}: {local} doesn't match the pinned size and hash")
                say(f"  {name}: verified; uploading")
                api.upload_file(path_or_fileobj=str(source["path"]), path_in_repo=name, repo_id=repo, commit_message=f"Add {name}")
                continue
            if source["kind"] == "copy":
                try:
                    api.copy_files(source["hf"], f"hf://{repo}/{name}")
                    say(f"  {name}: copied on the server")
                    continue
                except Exception as error:  # noqa: BLE001 - falls back to moving the bytes
                    say(f"  {name}: server copy unavailable ({type(error).__name__}); moving the bytes")
            path = Path(tmp) / name
            say(f"  {name}: downloading {source['url']}")
            download_to(source["url"], path)
            actual = sha256_of(path)
            if actual != sha or path.stat().st_size != size:
                raise SystemExit(f"{name}: source doesn't match the pinned hash ({actual})")
            say(f"  {name}: source verified; uploading")
            api.upload_file(path_or_fileobj=str(path), path_in_repo=name, repo_id=repo, commit_message=f"Add {name}")
            path.unlink()
        publish_text(api, repo, {"README.md": plan["card"], **plan["licenses"]})

    present = on_hub(api, repo)
    for name, (size, sha) in plan["files"].items():
        if present.get(name) != (size, sha):
            raise SystemExit(f"{name}: the Hub reports {present.get(name)}, expected {(size, sha)}")
        actual, length = stream_hash(f"https://huggingface.co/{repo}/resolve/main/{name}")
        if (length, actual) != (size, sha):
            raise SystemExit(f"{name}: downloaded {length} bytes hashing {actual}, expected {size} {sha}")
        say(f"  {name}: OK, {size:,} bytes, sha256 {sha}")


def plans(tmp, verify_only=False):
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    by_id = {m["id"]: m for m in catalog["models"]}
    for model_id, info in CATALOG_MODELS.items():
        model = by_id[model_id]
        default = model["files"][model["quant"]]
        repo_name = model["repository"].split("/")[1]
        base = re.search(r"^base_model: (\S+)", fetch(f"https://huggingface.co/{model['repository']}/raw/{model['revision']}/README.md"), re.M).group(1)
        files = {default["filename"]: (default["size"], default["sha256"])}
        entry = {"base": base, "repo": model["repository"], "revision": model["revision"], "files": files}
        yield {
            "repo": f"{ORG}/{repo_name}",
            "files": files,
            "card": card_for_catalog(model, info["license"], info["authors"], model["name"], entry),
            "licenses": license_files(info["license"]),
            "source": lambda name, m=model: {
                "kind": "copy",
                "hf": f"hf://{m['repository']}@{m['revision']}/{name}",
                "url": f"https://huggingface.co/{m['repository']}/resolve/{m['revision']}/{name}",
            },
        }
    legacy_source = lambda name: {"kind": "url", "url": f"{HANDY_BLOB}/{name}"}
    yield {
        "repo": f"{ORG}/whisper-ggml",
        "files": WHISPER_GGML,
        "card": card_for_whisper(WHISPER_GGML),
        "licenses": license_files("mit"),
        "source": legacy_source,
    }
    yield {
        "repo": f"{ORG}/breeze-asr-ggml",
        "files": BREEZE_GGML,
        "card": card_for_breeze(BREEZE_GGML),
        "licenses": license_files("apache"),
        "source": legacy_source,
    }
    runtime = None if verify_only else runtime_package(tmp)
    local = {ORT_PACKAGE: runtime, **slim_runtimes(tmp, runtime)} if runtime else {}
    for name, path in local.items():
        size, sha = ORT_FILES[name]
        if (path.stat().st_size, sha256_of(path)) != (size, sha):
            raise SystemExit(f"{name}: built {path.stat().st_size} bytes hashing {sha256_of(path)}, expected {size} {sha}")
    yield {
        "repo": f"{ORG}/onnxruntime",
        "files": ORT_FILES,
        "card": card_for_runtime(ORT_FILES),
        "licenses": runtime_notices(runtime) if runtime else {},
        "source": lambda name: {"kind": "local", "path": local[name]},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tmpdir")
    parser.add_argument("--verify-only", action="store_true")
    parser.add_argument("--only", help="publish just this repo, e.g. kusema/onnxruntime")
    parser.add_argument("--local-ai", action="store_true", help="only the built-in local AI repos (llama.cpp and the GGUF models)")
    parser.add_argument("--qwen9b", help="the Qwen3.5 9B GGUF built by the recipe, to upload it the first time")
    args = parser.parse_args()

    tmp = args.tmpdir or tempfile.mkdtemp(prefix="kusema-mirror-")
    os.makedirs(tmp, exist_ok=True)
    os.environ["HF_HUB_CACHE"] = os.path.join(tmp, "hub")
    os.environ["HF_XET_CACHE"] = os.path.join(tmp, "xet")
    from huggingface_hub import HfApi

    api = HfApi()
    say(f"Publishing as {api.whoami().get('name')}")
    all_plans = [] if args.local_ai else list(plans(tmp, args.verify_only))
    all_plans += list(local_ai_plans(args.qwen9b))
    if args.only:
        all_plans = [p for p in all_plans if p["repo"] == args.only]
    for plan in all_plans:
        publish(api, plan, tmp, args.verify_only)
        if not args.verify_only:
            say(f"  revision: {api.repo_info(plan['repo']).sha}")
    say(f"\nAll {sum(len(p['files']) for p in all_plans)} files verified.")


if __name__ == "__main__":
    sys.exit(main())
