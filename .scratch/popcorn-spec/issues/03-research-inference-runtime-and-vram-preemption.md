# Evaluate embeddable cross-platform inference runtimes, hardware profiling, and fast VRAM unloading

Type: research
Status: open

## Question

Popcorn's Rust Node must auto-manage its local inference backend across Linux, macOS, and Windows supporting Apple Silicon (Metal / unified memory), NVIDIA (CUDA), AMD (ROCm/Vulkan), and CPU fallback — while respecting the Member's hardware with fast, complete VRAM eviction when they return to their machine.

Investigate against primary sources:
1. Embeddable/managed inference runtimes: `llama.cpp` (`llama-server` child process vs `llama-cpp-2` FFI), `mistral.rs`, `mlx-lm` / `mlx-rs` (Apple Silicon), and Ollama (as comparison/reference)
2. **VRAM / unified-memory eviction**: How fast and reliably does each runtime fully release GPU VRAM / Apple Silicon wired memory on unload or process termination? Can in-flight completions be paused/checkpointed (e.g., KV-cache state save/restore) or only gracefully drained / aborted?
3. **Hardware profiling in Rust**: Primary-source capabilities of Rust crates (`sysinfo`, `nvml-wrapper`, `wgpu`, Metal / IOKit, Vulkan, ROCm SMI) to accurately enumerate multiple Compute Targets (VRAM, unified RAM budget, GPU architecture) and estimate runnable GGUF/MLX models & quantizations
4. **Binary distribution & footprint**: How cleanly can Popcorn bundle or auto-fetch GPU-accelerated backend binaries per OS/GPU without requiring Members to install CUDA toolkits or compile from source?
