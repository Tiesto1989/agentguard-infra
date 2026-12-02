//! Engine parameter registry: name, meaning, value type, candidates.
//! Meanings are derived from the real engine help output (llama.cpp --help,
//! strata engine --help). The tuning loop uses `candidates` to sweep values.

#[derive(Debug, Clone)]
pub struct Param {
    pub flag: &'static str,
    pub meaning: &'static str,
    pub value_type: &'static str, // "int" | "float" | "enum" | "bool"
    pub candidates: Vec<&'static str>,
}

use std::collections::HashMap;

pub fn llama_params() -> Vec<Param> {
    vec![
        Param { flag: "--n-gpu-layers", meaning: "Number of model layers to offload to the GPU (0 = CPU only).", value_type: "int", candidates: vec!["0", "12", "24", "48"] },
        Param { flag: "--ctx-size", meaning: "Context window size in tokens. Larger = more KV memory, slower per token if VRAM-bound.", value_type: "int", candidates: vec!["4096", "8192", "16384", "32768"] },
        Param { flag: "--cache-type-k", meaning: "KV cache type for keys: q8_0, q4_0, f16, bf16. Lower precision = less VRAM, more speed, less accuracy.", value_type: "enum", candidates: vec!["f16", "q8_0", "q4_0"] },
        Param { flag: "--cache-type-v", meaning: "KV cache type for values. q4_0/q8_0 save VRAM and speed up decode at a small accuracy cost.", value_type: "enum", candidates: vec!["f16", "q8_0", "q4_0"] },
        Param { flag: "-fa", meaning: "Flash Attention (-fa on/off). Faster and lower memory for long contexts.", value_type: "enum", candidates: vec!["on", "off"] },
        Param { flag: "--batch-size", meaning: "Logical batch size for prompt processing (tokens per batch). Larger = faster prefill.", value_type: "int", candidates: vec!["512", "1024", "2048", "4096"] },
        Param { flag: "--ubatch-size", meaning: "Physical batch size (tokens processed per forward pass). Must be <= batch-size.", value_type: "int", candidates: vec!["128", "256", "512"] },
        Param { flag: "--threads", meaning: "CPU threads for inference. More = faster on CPU-bound work.", value_type: "int", candidates: vec!["4", "8", "16"] },
        Param { flag: "--mmap", meaning: "Memory-map the model file. Faster load, lower RAM if shared; disable if RAM pressure.", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--temperature", meaning: "Sampling temperature. 0 = greedy/deterministic (best for benchmarking).", value_type: "float", candidates: vec!["0.0", "0.5", "0.8"] },
    ]
}

pub fn strata_params() -> Vec<Param> {
    vec![
        Param { flag: "--kv", meaning: "KV storage precision: fp16, int8, q4_0 (Hadamard-rotated), k8v4 (INT8 K + rotated Q4_0 V, 816 B/cell). Lower = less VRAM, faster decode.", value_type: "enum", candidates: vec!["fp16", "int8", "q4_0", "k8v4"] },
        Param { flag: "--kv-resident", meaning: "KV streaming: keep N cells of each QSA layer in VRAM (min 20480), rest in pinned RAM; freed VRAM goes to expert slots. 0 = all in VRAM.", value_type: "int", candidates: vec!["0", "32768", "65536"] },
        Param { flag: "--kv-grow", meaning: "KV takes VRAM only for cells requests reach; expert cache holds the rest, giving slots back as context grows.", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--spec", meaning: "MTP drafter verify window: how many tokens it proposes per check (setup writes 4; can grow to 8).", value_type: "int", candidates: vec!["2", "4", "6", "8"] },
        Param { flag: "--spec-min-p", meaning: "Confidence the draft layer must have to extend a verify window by another guess (setup writes 0.5).", value_type: "float", candidates: vec!["0.3", "0.5", "0.7"] },
        Param { flag: "--suffix-draft", meaning: "Prompt lookup: draft from an earlier repeat of the last N+1 tokens when it pays (default 3; 0 = MTP only).", value_type: "int", candidates: vec!["0", "3", "5"] },
        Param { flag: "--lookup-max-t", meaning: "Prompt-lookup windows up to N tokens (<=16). Each extra window costs a graph (~20-35 MiB VRAM).", value_type: "int", candidates: vec!["0", "8", "12"] },
        Param { flag: "--prefill", meaning: "Batched prompt processing in chunks of CHUNK tokens (needs --native); auto = largest chunk the expert cache can lend (up to 8192).", value_type: "enum", candidates: vec!["auto", "2048", "4096", "8192"] },
        Param { flag: "--expert-cache", meaning: "Keep N expert blobs resident in VRAM and compute their rows on the GPU. Default 0. Higher = fewer CPU pool drains.", value_type: "int", candidates: vec!["0", "5000", "10000"] },
        Param { flag: "--expert-cache-per-layer", meaning: "Give each layer its OWN expert slots instead of one shared counter (much higher hit rate: 21% at 8/layer vs 3% shared).", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--adapt-min-gain", meaning: "Adaptive tier swaps an expert in only when its routing count beats the replaced one by more than F (default 1.5; higher = fewer, surer swaps).", value_type: "float", candidates: vec!["1.0", "1.5", "2.0"] },
        Param { flag: "--adapt-async", meaning: "Adaptive swaps advance between verify windows instead of a window waiting for a whole round. Not bit-exact run to run.", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--max-context", meaning: "KV/state capacity in tokens. Larger = more KV memory; only raise if VRAM/RAM allow.", value_type: "int", candidates: vec!["8192", "32768", "131072", "262144"] },
        Param { flag: "--prompt-cache", meaning: "Keep N conversation checkpoints between requests (default 6, ~118 MB RAM each). 0 = read every prompt from start.", value_type: "int", candidates: vec!["0", "4", "6"] },
        Param { flag: "--conversation-cache-mib", meaning: "RAM budget for parked conversations (sized from free RAM, up to 8192; 0 = off).", value_type: "int", candidates: vec!["0", "1024", "4096"] },
        Param { flag: "--batch", meaning: "Decode up to N requests together in batch slots (2..8), each with its own session. Needs VRAM per slot.", value_type: "int", candidates: vec!["0", "2", "4"] },
        Param { flag: "--pool-workers", meaning: "CPU expert pool worker count. Default 0 = every physical core except the host loop.", value_type: "int", candidates: vec!["0", "4", "8"] },
        Param { flag: "--ram-keep-gib", meaning: "RAM to leave free for your own work (GiB). Expert arena used only if this much stays available.", value_type: "int", candidates: vec!["0", "4", "8"] },
        Param { flag: "--expert-cache-device1", meaning: "Fill CUDA1 with N experts or as many fit — peer GPU as adaptive expert-cache tier.", value_type: "enum", candidates: vec!["0", "auto"] },
        Param { flag: "--expert-cache-device2", meaning: "Fill CUDA2 with more experts — third GPU as expert-cache tier.", value_type: "enum", candidates: vec!["0", "auto"] },
        Param { flag: "--peer-device", meaning: "Second GPU as adaptive expert-cache tier (rows over P2P; also computes its experts' prompt rows).", value_type: "enum", candidates: vec!["0", "1", "2", "3"] },
        Param { flag: "--peer-reserve-mib", meaning: "VRAM the peer tier leaves free on its card (MiB).", value_type: "int", candidates: vec!["600", "1024", "2048"] },
        Param { flag: "--mmap-experts", meaning: "Opt OUT of the resident expert arena, back to MapViewOfFile. Depends on OS page cache.", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--shared-expert-arena", meaning: "Linux: back the resident arena with one MAP_SHARED file (put on /dev/shm).", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--resident-cpu-experts", meaning: "With mmap and static profile: keep experts the GPU cache doesn't hold resident in RAM.", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--no-ple", meaning: "Explicit diagnostic ablation of the PLE layer (layer 1's PLE silently skipped without --ple-gguf).", value_type: "bool", candidates: vec!["true", "false"] },
        Param { flag: "--short-read", meaning: "Read at most N fresh text tokens through decode windows instead of batched prompt path (0 = off).", value_type: "int", candidates: vec!["0", "64", "128"] },
        Param { flag: "--prompt-cache-every", meaning: "Also checkpoint every N fresh prompt tokens (0 = off).", value_type: "int", candidates: vec!["0", "8192", "16384"] },
        Param { flag: "--temperature", meaning: "Sampling temperature. 0 = greedy/deterministic (best for benchmarking).", value_type: "float", candidates: vec!["0.0", "0.55", "0.8"] },
    ]
}

pub fn ollama_params() -> Vec<Param> {
    // Ollama exposes a smaller surface; meanings from its API/model options.
    vec![
        Param { flag: "num_ctx", meaning: "Context window size in tokens (default 2048).", value_type: "int", candidates: vec!["2048", "4096", "8192", "16384"] },
        Param { flag: "num_gpu", meaning: "Number of layers to run on GPU (0 = CPU only).", value_type: "int", candidates: vec!["0", "12", "24", "999"] },
        Param { flag: "num_batch", meaning: "Batch size for prompt processing.", value_type: "int", candidates: vec!["512", "1024", "2048"] },
        Param { flag: "temperature", meaning: "Sampling temperature. 0 = deterministic (best for benchmarking).", value_type: "float", candidates: vec!["0.0", "0.5", "0.8"] },
    ]
}

pub fn params_for(engine: &str) -> Vec<Param> {
    match engine {
        "llama.cpp" => llama_params(),
        "strata" => strata_params(),
        "ollama" => ollama_params(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_has_params() {
        let sp = strata_params();
        assert!(!llama_params().is_empty());
        assert!(!sp.is_empty());
        let kv = sp.iter().find(|p| p.flag == "--kv").unwrap();
        assert!(kv.candidates.contains(&"k8v4"));
    }

    #[test]
    fn candidates_for_modes() {
        let fast = candidates_for("fast", "llama.cpp");
        assert!(fast.len() <= 3, "fast should be small, got {}", fast.len());
        let full = candidates_for("full", "llama.cpp");
        assert!(!full.is_empty());
        let standard = candidates_for("standard", "ollama");
        assert!(standard.contains_key("num_ctx"));
    }
}

pub fn candidates_for(mode: &str, engine: &str) -> HashMap<String, Vec<String>> {
    let all = params_for(engine);
    let quick_flags: &[&str] = match engine {
        "llama.cpp" => &["--cache-type-v", "--cache-type-k", "-fa", "--ctx-size", "--n-gpu-layers", "--temperature"],
        "ollama" => &["num_ctx", "num_gpu", "num_batch", "temperature"],
        "strata" => &["--spec", "--kv", "--expert-cache", "--temperature", "--expert-cache-per-layer", "--adapt-async", "--mmap-experts", "--peer-device"],
        _ => &[],
    };
    let fast_flags: &[&str] = match engine {
        "llama.cpp" => &["--cache-type-v", "--ctx-size"],
        "ollama" => &["num_ctx", "num_gpu"],
        "strata" => &["--spec", "--kv"],
        _ => &[],
    };

    let mut result = HashMap::new();
    for p in all {
        match mode {
            "fast" => {
                if fast_flags.contains(&p.flag) {
                    result.insert(p.flag.to_string(), p.candidates.iter().map(|s| s.to_string()).collect());
                }
            }
            "standard" => {
                if quick_flags.contains(&p.flag) {
                    result.insert(p.flag.to_string(), p.candidates.iter().map(|s| s.to_string()).collect());
                }
            }
            "full" | _ => {
                result.insert(p.flag.to_string(), p.candidates.iter().map(|s| s.to_string()).collect());
            }
        }
    }
    result
}
