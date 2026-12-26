# Visual alignment references

Capture method: `screencapture -o -x -l<window-id>` on the same default workspace
(`~/.reqora/projects/69c2d44c-072d-411b-b9dd-74c182d78191`), one light and one
dark pass. Web is the Tauri desktop build in the main checkout
(`src-tauri/target/debug/reqora`), not a bare Vite dev page, because the app
loads its workspace through Tauri IPC.

## Before / after

| State | Image |
| --- | --- |
| Before (stale debug binary with broken RGB packing: cyan background, pink brand) | `before-cyan-theme.png` |
| After first palette/binary fix (neutral light, black primary button, missing rail icons) | `after-theme-fix-light.png` |
| After full visual/a11y alignment (light) | `gpui-light-main.png` |

## Web references

| State | Image |
| --- | --- |
| Light main editor + response panel | `web-light-main.png` |
| Dark main editor + response panel | `web-dark-main.png` |
| Light settings modal | `web-light-settings.png` |

## GPUI after (dark)

| State | Image |
| --- | --- |
| Dark main editor + response panel | `gpui-dark-main.png` |

## Round 2 paired captures (1536×975, light, Chinese, same workspace)

| State | Web | GPUI | Side-by-side | Pixel diff |
| --- | --- | --- | --- | --- |
| Main editor (`接口管理`) | `web-main-light.png` (1536×974) | `gpui-main-light.png` (1536×975) | `web-vs-gpui-main-light.png` | `diff-main-light.png` (6.01% of content pixels differ at threshold 8) |
| Settings modal | `web-settings-light.png` | `gpui-settings-light.png` | `web-vs-gpui-settings-light.png` | `diff-settings-light.png` (61.98%: modal frame/nav/footer match, inner panels differ) |
| Side page (`用例`) | `web-cases-light.png` | `gpui-cases-light.png` | `web-vs-gpui-cases-light.png` | `diff-cases-light.png` (14.46%: Web keeps request pane, GPUI has a dedicated cases page) |

Diff images crop both windows to the app content area (y=33, 1536×941) before comparing.
Web window height is 974 vs GPUI 975 because macOS caps the Web window at the visible frame.
See `PARITY.md` → 轮次 3 for the residual-difference list and `tokens.md` §4.1 for startup defaults.

## Root cause of the cyan/pink screenshot

The old `theme/mod.rs::c(r, g, b)` built RGB as
`r * 0x010101 + g * 0x000100 + b`, which overflows into the high byte:
`c(255, 255, 255)` became `0x0100FFFE` → `(0, 255, 254)` (cyan), and
`brand[0] = c(235, 245, 255)` became `(236, 225, 234)` (pink). Commit `606dc5e`
already replaced it with `((r as u32) << 16) | ((g as u32) << 8) | b`.
The screenshot in the report came from a stale `target/debug/reqora-gpui`
binary (mtime Dec 25 22:51) that predated that fix. Rebuilding the current
HEAD removes the cyan/pink cast; this pass then aligned the remaining
gpui-component theme defaults, icon assets, topbar, tabs, rail, and status bar.
