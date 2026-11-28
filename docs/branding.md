# NOVA branding assets

## Source

The supplied logo is `logo.png` in the project root.

- Format: PNG
- Dimensions: 1500 × 1500 (square)
- SHA-256: `609FE582EA2F2686D0FF76E202C32367D9C8C0A2BDA173032D83BBD32D9D19FA`
- The original file is preserved unchanged. All derived assets are generated from it with uniform scaling and no recoloring.

## Generated assets

| Asset | Source | Derivation |
| --- | --- | --- |
| `public/nova-logo.png` | `logo.png` | Exact copy of the supplied original for dashboard/desktop UI. |
| `public/nova-favicon.png` | `logo.png` | 64 × 64 PNG, uniformly downscaled; linked as the document favicon. |
| `src-tauri/icons/icon.png` | `logo.png` | 512 × 512 PNG, uniformly downscaled; Tauri icon source. |
| `src-tauri/icons/32x32.png` | `logo.png` | 32 × 32 PNG, uniformly downscaled. |
| `src-tauri/icons/128x128.png` | `logo.png` | 128 × 128 PNG, uniformly downscaled. |
| `src-tauri/icons/128x128@2x.png` | `logo.png` | 256 × 256 PNG, uniformly downscaled. |
| `src-tauri/icons/icon.ico` | `logo.png` | Windows ICO containing PNG-encoded frames at 16, 32, 48, 64, 128, and 256 px. |

## Usage

- Desktop/dashboard navigation: `src/components/layout/Sidebar.tsx`
- First-run/loading surface: `src/components/layout/PrivacyGate.tsx`
- Browser/dashboard tab icon: `index.html`
- Windows application/window icon: `src-tauri/tauri.conf.json` bundle icon list, using `src-tauri/icons/icon.ico`

All UI placements use `object-fit: contain` with equal width and height so the logo proportions are preserved. No gradients, animation, recoloring, or decorative effects were added.
