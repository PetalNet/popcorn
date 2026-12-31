# Design user-first scheduling, Quiet Hours, idle/game detection, and VRAM preemption

Type: grilling
Status: open
Blocked by: 03, 04

## Question

Define the complete user-respecting Node availability & resource lifecycle:
1. How do scheduled **Quiet Hours** (when the Node is off-limits to the Collective), automatic keyboard/mouse idle detection, and GPU-heavy app (e.g., gaming / video editing) triggers interact?
2. When a Member returns to their machine mid-inference, what is the exact preemption policy — graceful drain of the current completion while blocking new requests vs immediate abort vs pause/checkpoint — and how fast is full VRAM/unified-memory unloading guaranteed?
3. How are disk space quotas enforced for model downloads, and how are multiple Compute Targets on a single Node scheduled independently (e.g., primary gaming GPU pauses while secondary GPU or CPU stays available)?
