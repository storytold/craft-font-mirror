# craft-font-mirror

The records behind the Craft font mirror: open-licence fonts hosted at fonts.artcraft.build. This repository holds the upstream allowlist, one manifest per font family and the tombstone list. [docs/SPEC.md](docs/SPEC.md) defines the formats, the acceptance and provenance rules, and how the font index and the mirror service use them.

Status: specification and the fetch and verify tool (`craft-font-mirror run --work <new dir> --report <file>`). The pilot allowlist and manifests are in `pilot/allowlist.toml` and `families/`.

## No font files here

Craft's rule is that font files go in storytold/craft-fonts. This repository deliberately keeps font bytes out of git:

- A manifest names a font by its upstream location and its sha256. The upstream repository or release is the source of the bytes.
- The mirror service fetches each file from the URL the font index gives, checks its sha256 and stores it by that hash with its licence beside it.
- The files stay exactly as upstream published them, so a manifest's hash is the upstream file's hash.

`.gitignore` excludes `*.ttf`, `*.otf`, `*.woff` and `*.woff2`, so a font file can't be committed here by accident.

## Contents

| Path | Contents |
|---|---|
| `allowlist.toml` | The upstreams fonts may come from, each pinned |
| `families/<slug>.json` | One family: files, hashes, licence, provenance, review state |
| `removed.toml` | Fonts the mirror must never add again |
| `docs/SPEC.md` | The specification |

## Licences

Only fonts under the licences in section 4 of the specification are accepted. Each family's manifest records its licence file and the checks that passed, and each font stays under its own licence.
