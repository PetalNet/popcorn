# Evaluate embeddable cross-platform inference runtimes, hardware profiling, and fast VRAM unloading

Type: research
Status: resolved

## Question

Popcorn's Rust Node must auto-manage its local inference backend across Linux, macOS, and Windows supporting Apple Silicon (Metal / unified memory), NVIDIA (CUDA), AMD (ROCm/Vulkan), and CPU fallback — while respecting the Member's hardware with fast, complete VRAM eviction when they return to their machine.

Investigate against primary sources:
1. Embeddable/managed inference runtimes: `llama.cpp` (`llama-server` child process vs `llama-cpp-2` FFI), `mistral.rs`, `mlx-lm` / `mlx-rs` (Apple Silicon), and Ollama (as comparison/reference)
2. **VRAM / unified-memory eviction**: How fast and reliably does each runtime fully release GPU VRAM / Apple Silicon wired memory on unload or process termination? Can in-flight completions be paused/checkpointed (e.g., KV-cache state save/restore) or only gracefully drained / aborted?
3. **Hardware profiling in Rust**: Primary-source capabilities of Rust crates (`sysinfo`, `nvml-wrapper`, `wgpu`, Metal / IOKit, Vulkan, ROCm SMI) to accurately enumerate multiple Compute Targets (VRAM, unified RAM budget, GPU architecture) and estimate runnable GGUF/MLX models & quantizations
4. **Binary distribution & footprint**: How cleanly can Popcorn bundle or auto-fetch GPU-accelerated backend binaries per OS/GPU without requiring Members to install CUDA toolkits or compile from source?

## Answer

Use **one supervised, single-model `llama-server` child process per active Compute Target**, stop/reap it when the Member returns, and measure OS VRAM/wired-memory recovery separately from process exit.

- **Runtime & backends**: Start with GGUF across Metal (Apple Silicon), CUDA (NVIDIA), Vulkan (AMD), and Member-permitted CPU fallback; qualify ROCm separately.
- **Preemption & VRAM eviction**: Close new admission immediately upon Member return, drain only within a Member-approved grace period, then abort and reap the child process; measure actual VRAM & Apple unified wired-memory reclamation latencies per OS.
- **KV-cache pause reality**: `llama-server` defers saving a busy slot, so Phase 1 should NOT promise seamless mid-stream pause/resume — report interrupted streams cleanly to the Harness instead.
- **Hardware profiling**: Combine `sysinfo` with platform-specific GPU probes, count unified/shared memory pools once, and validate model fit against measured peak usage.
- **Binary distribution**: Bundle a small baseline binary and auto-fetch pinned accelerator packages on demand (e.g., Windows x64 Vulkan ~30 MiB vs CUDA+runtime ~627 MiB).

**Full report**: [03-inference-runtime-and-vram-preemption.md](../../../docs/research/03-inference-runtime-and-vram-preemption.md) (branch `research/inference-runtime-and-vram-preemption`).
