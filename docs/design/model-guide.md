# Model guide: the Models page

Status: released in 0.4.0. The long list (`library.json`), search and size picker came in 0.7.0.

The Models page shows which local models suit this computer, what each one is
good for and what it needs, and downloads them through Ollama. Before this,
people had to know a model's name and type `ollama pull` themselves.

## Decisions

- **The list ships with NOVA** (`catalog.json` and `library.json` in
  `nova-agent/src/model_guide/`).
  The page works offline and nothing about the computer is sent anywhere. New
  models only appear in new NOVA versions.
- **Two lists.** `catalog.json` has the hand-picked models, and only those are
  suggested. `library.json` has the rest of Ollama's library that can chat and
  can be downloaded. NOVA hasn't tested each of those, and the page says so.
- **One card per family**, with a size picker. It starts at the largest size
  that runs well, or the smallest when none does.
- **Left out:** models that only make search indexes, return scores, filter
  unsafe text or speak, models that only run in the cloud, and versions that
  only run on Macs.
- **Only listed models can be downloaded** through NOVA's API. The request
  names a model; it can't name another registry or an address.
- **Downloads run in the engine**, so they continue while other pages are open.
  They stop when NOVA closes. Ollama keeps the partial file, and downloading
  again continues from there.
- **Ratings are estimates and say so.** The page shows no speed figures,
  because NOVA can't know them for other people's hardware.
- **Unknown stays unknown.** If a graphics card's memory can't be read, the page
  says so and the user can enter it. That value is kept in the app's local
  storage, and is only used for the ratings.

## Ratings

The estimate is `download size × 1.05 + 0.5 GB`. It was checked against
Ollama 0.40.21 with 4,096 tokens of context, on a Radeon RX 9070 series card
(16 GB) with 32 GB of RAM:

| Model | Download | Memory used | Estimate | On the card | Tokens/s |
|---|---|---|---|---|---|
| `qwen3.5:9b` | 6.6 GB | 5.6 GB | 7.4 GB | all | 61 |
| `deepseek-r1:14b` | 9.0 GB | 9.5 GB | 9.9 GB | all | 46 |
| `gpt-oss:20b` | 13.8 GB | 12.7 GB | 15.0 GB | all | 83 |
| `qwen4:latest` | 37.0 GB | 28.9 GB | 39.3 GB | about half | 17 |
| `qwen3.5:9b`, processor only | 6.6 GB | – | 7.4 GB | none | 10 |

| Rating | Rule |
|---|---|
| Runs great | At most 80% of graphics memory |
| Tight fit | At most 97% of graphics memory |
| Slow | Fits in graphics memory plus RAM, keeping 4 GB of RAM free |
| Too big | Anything larger |

Several cards of one brand are added together. Graphics built into the
processor are not counted. Apple silicon counts two thirds of memory (three
quarters above 36 GB) as graphics memory; this has not been checked on a Mac.

The suggestion is the first hand-picked model in the list that runs great, then the first
that is a tight fit, then the smallest slow one. The hand-picked list is ordered with the
most capable models first, which is a judgement by size and age, not a
benchmark.

## Reading the hardware

| System | Graphics memory | Tested on real hardware |
|---|---|---|
| Linux, AMD | `mem_info_vram_total` in `/sys/class/drm` | Yes |
| Linux, NVIDIA | `nvidia-smi` | No, only its output format |
| Linux, Intel Arc | Not reported; the user enters it | No |
| Windows | Display driver's registry entry, then `nvidia-smi` | No, only the output format |
| macOS | Shared memory from `sysctl` | No |

Free disk space is read where Ollama usually keeps models (`OLLAMA_MODELS`,
`/var/lib/ollama`, `/usr/share/ollama`, `~/.ollama`). Ollama's API doesn't say
which folder it uses. A download needs its own size plus 2 GB.

## Updating the long list

```bash
node scripts/update-model-library.mjs
```

It reads ollama.com and its registry (about a minute) and rewrites
`library.json`. Names, makers and descriptions come from `families.json` and are
written by hand; the script lists new models that still need an entry there. It
also takes the order (most popular first), the date and the abilities from the
library page.

The library lists abilities per family, but not every size has them. When a
model has a prompt template, the script only believes "tools" if the template
uses them. This was checked with `deepseek-r1:14b`, which Ollama reports as able
to use tools: asked to use one, it never did.

## The website's list

`site/models.html` shows the same models. `scripts/build-site-models.mjs` writes
them into the page, and `update-model-library.mjs` runs it too. After editing
`catalog.json` by hand, run it yourself; a test fails when the page is out of
date. The site goes live on every push, so push list changes together with the
release that has them.

## Updating the hand-picked list

Sizes come from the registry manifest
(`https://registry.ollama.ai/v2/library/<name>/manifests/<tag>`, the sum of the
layers), and `requires` from the manifest's config. `aliases` are tags with the
same manifest digest, checked on 2026-12-25. Uses follow the capabilities on
the model's library page: `tools` → files, `vision` → images, `thinking` →
reasoning, and coding where the page says so.
