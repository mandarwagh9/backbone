# Fixtures

`profiles/` holds hardware profiles for testing. Each file says where it came from in its `origin` field:

- `detected`: written by `backbone doctor --save` on a real computer.
- `simulated`: written by hand. It shows what Backbone would do with such readings and proves nothing about the real hardware.

The `sim-mac-...` profiles take the GPU memory from logs that people posted at https://github.com/ggml-org/llama.cpp/issues, with the issue number in each file. RAM and version are from the same posts where they say it, cores from Apple's specifications.

`recorded/` holds what a system printed. `sysctl-macos-26.7.3-virtual-m1.txt` is from the public build log of stable-diffusion.cpp (GitHub Actions, 23 December 2026), a virtual Mac with an M1 and 7 GB. It holds only the lines about processor, memory and version.

`expected-picks/` holds the reviewed plan for each profile. When a planner or catalog change alters one, run `UPDATE_PICKS=1 cargo test -p backbone-planner`, read the diff, and commit it only if the new picks make sense.
