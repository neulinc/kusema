//! The built-in local AI's files: llama.cpp's official Windows Vulkan build
//! and the GGUF models, each pinned (revision, size, SHA-256) and mirrored at
//! huggingface.co/kusema (`scripts/kusema_mirror.py` publishes the same
//! files). The release check lists every URL here (`download_manifest`).
//!
//! Memory figures are what each model needed on the test laptop
//! (2026-12-28, Ryzen 5 5600H, llama.cpp b13759 with `--no-repack`): the
//! process's working set at each context size, file included. See
//! docs/smart-setup-benchmark.md. The fit check in `memory` uses them.

use serde::{Deserialize, Serialize};
use specta::Type;

/// llama.cpp release the runtime comes from (MIT).
pub const LLAMA_BUILD: &str = "b13759";
pub const LLAMA_ZIP: &str = "llama-b13759-bin-win-vulkan-x64.zip";
pub const LLAMA_ZIP_SIZE: u64 = 31_213_082;
pub const LLAMA_ZIP_SHA256: &str =
    "fd87831806e9cfb0287c46d0d923fd31fc040abbc57b0e3c72177a800963d8b8";
const LLAMA_MIRROR: &str = "https://huggingface.co/kusema/llama-cpp-runtime/resolve";
const LLAMA_MIRROR_REVISION: &str = "7766ccf6e50923c6a122bbbbfe6d894ce8cd17cf";
const LLAMA_ORIGINAL: &str =
    "https://github.com/ggml-org/llama.cpp/releases/download/b13759/llama-b13759-bin-win-vulkan-x64.zip";

/// What's unpacked from the zip: llama-server and the libraries it loads,
/// each checked against its hash before every start. Nothing else in the
/// zip is kept (no other tools, no RPC server).
pub const RUNTIME_FILES: &[(&str, &str)] = &[
    (
        "llama-server.exe",
        "b86ef6f817c3fd1b1083df1bcc86161ba91b2885859362e1c9ba9c24f0cc206a",
    ),
    (
        "llama-server-impl.dll",
        "687d3294b4b09a1f123262fe13efd6bb0a6af566de5a75060e2042a1e08aa04d",
    ),
    (
        "llama-common.dll",
        "3d730f4549f6860598480354de7fc2044546262ce12939ab86c60f09726b49b3",
    ),
    (
        "llama.dll",
        "016e5efc24568efb8f08f51807b32a6700e5cc4a3813a67bc6d7f216043ae72b",
    ),
    (
        "mtmd.dll",
        "6654b0952bc0c4d8c3092ea2c4c2b3c4e3dddb06923f27cd487f544e41c4c47d",
    ),
    (
        "ggml.dll",
        "16cbd502a0222f4e9de3d84aba5349893405ca4e0ecd292424e20c42226b6048",
    ),
    (
        "ggml-base.dll",
        "06320dc1a7561e9b9476df6363933d90642f6b485ccab941cf65755579c1a3ed",
    ),
    (
        "ggml-vulkan.dll",
        "8afea610c586b7a8a2c8bbea1821b87e1fc294c1233ad0743e711ebfe549cbe0",
    ),
    (
        "libomp.dll",
        "1e4222f195d84e7355109d778e751dfe3c085e42c947f7fe3d7853181329dd40",
    ),
    (
        "LICENSE-LLVM-OpenMP",
        "fdad1758a9e1f9d5a81e18879b3406772115edc92c24bfa36b70c654f325e8e4",
    ),
    // One CPU library per processor family; llama.cpp picks the best one.
    (
        "ggml-cpu-x64.dll",
        "f803d69eb6e79919a4c2e9df2aa5b09340b4cdabf5dd1b8df39ab80d15d3500f",
    ),
    (
        "ggml-cpu-sse42.dll",
        "48f6831b70e6becd798670a109dfafeaaa571813d37cc0a4420bcdabbec7b16d",
    ),
    (
        "ggml-cpu-sandybridge.dll",
        "fa130f0eba701ea52c01f539e2f8da574a6e32d0a2bf8f2fb244dd44664986de",
    ),
    (
        "ggml-cpu-ivybridge.dll",
        "67b79e792d15b42f1a862f4bca2d1de09bdd3b0853e75bdffcb1d114742158e4",
    ),
    (
        "ggml-cpu-piledriver.dll",
        "c81e902bb6718afd8fa0fdff421d37b04872c3cd02b4173982dd2f2f9ff1e94e",
    ),
    (
        "ggml-cpu-haswell.dll",
        "bf262339a8c248beeb45808b3dc8d6d0c2d27fd7cd46bfbab78d5bcfb0c11dd3",
    ),
    (
        "ggml-cpu-skylakex.dll",
        "7af9cc54a601910868e4a57fd589c64309882d5445a75b9dd9716686a92f8248",
    ),
    (
        "ggml-cpu-cannonlake.dll",
        "25dbab26729fdd0b997b48edba157e8db01287633cf92f60e23870af212ad437",
    ),
    (
        "ggml-cpu-cascadelake.dll",
        "21276f350473d42308e2bd372ccd5d78699e87636f3eb719006d02acc2b6e73d",
    ),
    (
        "ggml-cpu-icelake.dll",
        "4e9597d5150c68977bda83e5c96b98660e88027926e1b91e4dab49e3a7a5e266",
    ),
    (
        "ggml-cpu-cooperlake.dll",
        "83f3afc7b987577df083cc0af3999db3c8aa511de272b3bba4dd82ee18aaa51f",
    ),
    (
        "ggml-cpu-alderlake.dll",
        "a5af43badd61e377ec3ec51944e157e4104a622f1537d69dfd5c1ef820f4a1ee",
    ),
    (
        "ggml-cpu-sapphirerapids.dll",
        "9beb8f98419ef415e2cabf88f5f1dc9d4e58e9101e589b10f011516cc9d55724",
    ),
    (
        "ggml-cpu-zen4.dll",
        "6f358e6be850c873cb43f2b692d9ec04b31faf92563dac5c6e38526565c140d7",
    ),
];

pub const SERVER_EXE: &str = "llama-server.exe";

/// The runtime zip's sources, tried in order: Kusema's mirror, then
/// llama.cpp's own release. Each is checked against the same size and hash.
pub fn runtime_urls() -> Vec<String> {
    vec![
        format!("{LLAMA_MIRROR}/{LLAMA_MIRROR_REVISION}/{LLAMA_ZIP}"),
        LLAMA_ORIGINAL.to_string(),
    ]
}

/// Which notes a model can be trusted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum NotesMode {
    /// Below a 30B-class model: notes are key transcript lines quoted word
    /// for word, checked against the transcript, never a summary.
    Extract,
    /// A 30B-class model (or cloud AI): written notes, with the facts check.
    Full,
}

/// Where a model's developer is based, for organizations with model-origin
/// policies. Shown under Customize; never a judgement of quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    China,
    UsEu,
}

pub struct BuiltInModel {
    /// Kusema's id, also the `LocalAIModel` policy value.
    pub id: &'static str,
    pub label: &'static str,
    pub developer: &'static str,
    pub origin: Origin,
    pub license: &'static str,
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    mirror_repo: &'static str,
    mirror_revision: &'static str,
    /// The unmodified original, if this is a copy: (repo, revision).
    original: Option<(&'static str, &'static str)>,
    pub notes: NotesMode,
    /// Measured on the test laptop as safe for the transcript correction
    /// pass (no dropped lines, no meaning changes in the benchmark).
    pub correction_ok: bool,
    /// The largest context Kusema gives it. Qwen3.5 and 3.6 keep context
    /// cheap, so meetings fit in one pass; Ministral's grows fast.
    pub max_context: u32,
    /// (context tokens, MB of memory needed) at each step Kusema uses.
    pub memory_mb: &'static [(u32, u64)],
    /// The figures above were measured here; false for estimates.
    pub measured: bool,
}

pub const QWEN_4B: &str = "qwen3.5-4b";
pub const QWEN_9B: &str = "qwen3.5-9b";
pub const QWEN_35B: &str = "qwen3.6-35b-a3b";
pub const MINISTRAL_8B: &str = "ministral-3-8b";

pub const MODELS: &[BuiltInModel] = &[
    BuiltInModel {
        id: QWEN_4B,
        label: "Qwen3.5 4B",
        developer: "Qwen (Alibaba Cloud)",
        origin: Origin::China,
        license: "Apache-2.0",
        file: "Qwen3.5-4B-Q4_K_M.gguf",
        size: 3_032_091_584,
        sha256: "217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14",
        mirror_repo: "kusema/Qwen3.5-4B-GGUF",
        mirror_revision: "9550fb0cfbf7e764bfc781a892a123c614317969",
        original: Some((
            "ggml-org/Qwen3.5-4B-GGUF",
            "8d43d974efc48399cb58957ad49c8b26bf5a109c",
        )),
        notes: NotesMode::Extract,
        correction_ok: true,
        max_context: 65_536,
        memory_mb: &[
            (8_192, 5_200),
            (16_384, 5_430),
            (32_768, 5_940),
            (65_536, 6_960),
        ],
        measured: true,
    },
    BuiltInModel {
        id: QWEN_9B,
        label: "Qwen3.5 9B",
        developer: "Qwen (Alibaba Cloud)",
        origin: Origin::China,
        license: "Apache-2.0",
        file: "Qwen3.5-9B-Q4_K_M.gguf",
        size: 5_832_000_192,
        sha256: "da5a9208a944a08b8fa75dd177c83356f52bbb7125d9e901ac0aa82ccd38c1fd",
        mirror_repo: "kusema/Qwen3.5-9B-GGUF",
        mirror_revision: "aa8dc69efd576506e7330e78fe748df7a0a5b26f",
        // Quantized by Kusema from Qwen's own weights (recipe on the model card).
        original: None,
        notes: NotesMode::Extract,
        // It added vocabulary words and changed "days" to a street name in
        // the benchmark; the correction checks reject both kinds of change.
        correction_ok: true,
        max_context: 65_536,
        memory_mb: &[
            (8_192, 8_700),
            (16_384, 8_910),
            (32_768, 9_420),
            (65_536, 10_440),
        ],
        measured: true,
    },
    BuiltInModel {
        id: QWEN_35B,
        label: "Qwen3.6 35B-A3B",
        developer: "Qwen (Alibaba Cloud)",
        origin: Origin::China,
        license: "Apache-2.0",
        file: "Qwen3.6-35B-A3B-Q4_K_M.gguf",
        size: 20_542_732_576,
        sha256: "f4ffe03c9139e6a905a5d346f77d9fabdd179367c3280dfd005d1e75ca5ed8c8",
        mirror_repo: "kusema/Qwen3.6-35B-A3B-GGUF",
        mirror_revision: "e0e9625994c9a2ec3ce73ee19d6f063b39c16b82",
        original: Some((
            "ggml-org/Qwen3.6-35B-A3B-GGUF",
            "52f9f9b8052fb9c8b69bba4a95eda0f319ac3d2a",
        )),
        notes: NotesMode::Full,
        correction_ok: true,
        max_context: 65_536,
        // Estimated: the file, plus its 10 attention layers' context
        // (about 20 KB a token) and working buffers. Untested on a 32 GB
        // computer; generous on purpose.
        memory_mb: &[
            (8_192, 22_000),
            (16_384, 22_300),
            (32_768, 22_800),
            (65_536, 23_800),
        ],
        measured: false,
    },
    BuiltInModel {
        id: MINISTRAL_8B,
        label: "Ministral 3 8B",
        developer: "Mistral AI",
        origin: Origin::UsEu,
        license: "Apache-2.0",
        file: "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf",
        size: 5_198_911_904,
        sha256: "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761",
        mirror_repo: "kusema/Ministral-3-8B-Instruct-2512-GGUF",
        mirror_revision: "50f5d15787d879e1465eb4c02fab1f054771bbeb",
        original: Some((
            "mistralai/Ministral-3-8B-Instruct-2512-GGUF",
            "0102285ad796bd99af90f58de616092e5630e970",
        )),
        notes: NotesMode::Extract,
        // Deleted a patient's lines in the benchmark, twice.
        correction_ok: false,
        max_context: 32_768,
        memory_mb: &[(8_192, 9_630), (16_384, 10_650), (32_768, 12_800)],
        measured: true,
    },
];

impl BuiltInModel {
    /// Where to download it, in order: the mirror, then the original.
    pub fn urls(&self) -> Vec<String> {
        let mut urls = vec![format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.mirror_repo, self.mirror_revision, self.file
        )];
        if let Some((repo, revision)) = self.original {
            urls.push(format!(
                "https://huggingface.co/{repo}/resolve/{revision}/{}",
                self.file
            ));
        }
        urls
    }

    pub fn size_mb(&self) -> u64 {
        self.size.div_ceil(1024 * 1024)
    }

    /// Context sizes Kusema may run it at, smallest first.
    pub fn context_steps(&self) -> impl Iterator<Item = u32> + '_ {
        self.memory_mb.iter().map(|(ctx, _)| *ctx)
    }

    /// Memory needed at `ctx` (the next step up if between steps).
    pub fn memory_at(&self, ctx: u32) -> u64 {
        self.memory_mb
            .iter()
            .find(|(step, _)| *step >= ctx)
            .or(self.memory_mb.last())
            .map(|(_, mb)| *mb)
            .unwrap_or(u64::MAX)
    }
}

pub fn model(id: &str) -> Option<&'static BuiltInModel> {
    MODELS.iter().find(|m| m.id == id.trim())
}

/// Every URL the built-in local AI can download, for the release check:
/// (what, url, size, sha256).
#[cfg(test)]
pub fn download_urls() -> Vec<(String, String, u64, String)> {
    let mut out: Vec<(String, String, u64, String)> = runtime_urls()
        .into_iter()
        .map(|url| {
            (
                "local AI runtime".to_string(),
                url,
                LLAMA_ZIP_SIZE,
                LLAMA_ZIP_SHA256.to_string(),
            )
        })
        .collect();
    for m in MODELS {
        for url in m.urls() {
            out.push((
                format!("local AI model {}", m.id),
                url,
                m.size,
                m.sha256.to_string(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_sha(s: &str) -> bool {
        s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
    }
    fn is_revision(s: &str) -> bool {
        s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
    }

    #[test]
    fn everything_is_pinned() {
        assert!(is_sha(LLAMA_ZIP_SHA256));
        assert!(is_revision(LLAMA_MIRROR_REVISION), "mirror revision");
        for (name, sha) in RUNTIME_FILES {
            assert!(is_sha(sha), "{name}");
        }
        assert!(RUNTIME_FILES.iter().any(|(n, _)| *n == SERVER_EXE));
        for m in MODELS {
            assert!(is_sha(m.sha256), "{}", m.id);
            assert!(is_revision(m.mirror_revision), "{}", m.id);
            if let Some((_, revision)) = m.original {
                assert!(is_revision(revision), "{}", m.id);
            }
            assert_eq!(m.license, "Apache-2.0");
            for url in m.urls() {
                assert!(url.starts_with("https://huggingface.co/"));
                assert!(!url.contains("/main/"), "never a moving branch: {url}");
            }
            // Steps ascend, and the largest is the model's limit.
            let steps: Vec<u32> = m.context_steps().collect();
            assert!(steps.windows(2).all(|w| w[0] < w[1]), "{}", m.id);
            assert_eq!(*steps.last().unwrap(), m.max_context, "{}", m.id);
            assert!(m.memory_mb.windows(2).all(|w| w[0].1 <= w[1].1));
            // Every figure leaves room for the file itself.
            assert!(m.memory_at(8_192) > m.size_mb(), "{}", m.id);
        }
    }

    #[test]
    fn decisions_from_the_benchmark() {
        // Only the 30B-class model writes full notes.
        let full: Vec<&str> = MODELS
            .iter()
            .filter(|m| m.notes == NotesMode::Full)
            .map(|m| m.id)
            .collect();
        assert_eq!(full, [QWEN_35B]);
        // Never Ministral for the correction pass; the 4B is allowed.
        assert!(!model(MINISTRAL_8B).unwrap().correction_ok);
        assert!(model(QWEN_4B).unwrap().correction_ok);
        // The US/EU option.
        assert_eq!(model(MINISTRAL_8B).unwrap().origin, Origin::UsEu);
    }

    #[test]
    fn memory_between_steps_rounds_up() {
        let m = model(QWEN_4B).unwrap();
        assert_eq!(m.memory_at(8_192), 5_200);
        assert_eq!(m.memory_at(10_000), 5_430);
        assert_eq!(m.memory_at(200_000), 6_960);
    }
}
