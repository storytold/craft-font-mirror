# Craft font mirror: specification

This document defines what the mirror accepts, how it records it, and how the records reach the font index and the mirror service. The key words MUST, SHOULD and MAY are used as in RFC 2119.

The mirror is a set of text records. It holds no font bytes: a font's bytes live at its upstream and, after sync, in the mirror service's store under their sha256.

## 1. Layout

```text
allowlist.toml         the upstreams the mirror may take fonts from (section 2)
removed.toml           tombstones (section 6)
families/<slug>.json   one manifest per family (section 3)
docs/SPEC.md           this document
```

Every file is UTF-8 with `\n` line ends and a final newline. Every list is sorted, so the same input gives the same bytes and a change diffs per family.

## 2. Allowlist (`allowlist.toml`)

The allowlist is the only place an upstream is named. The pipeline fetches from nothing else. One `[[upstream]]` table per upstream, sorted by `id`, no two with the same `id` or the same (`url`, `pin`).

```toml
schema = 1

[[upstream]]
id = "rsms-inter"
kind = "git"
url = "https://github.com/rsms/inter"
tag = "v4.1"
commit = "9f5b4d0e7c6a1f0d5e0f3c7a2b1d4e6f8a9b0c1d"
license = "OFL-1.1"
paths = ["docs/font-files/*.otf"]
notes = "Author's repository; the OFL.txt at the root covers all files."

[[upstream]]
id = "example-foundry-sans"
kind = "release-zip"
url = "https://github.com/example/sans"
tag = "v2.0"
asset = "ExampleSans-2.0.zip"
asset_sha256 = "…64 hex characters…"
license = "OFL-1.1"
notes = "Foundry's release; the repository holds sources only."
```

Fields:

| Field | Required | Meaning |
|---|---|---|
| `id` | yes | Stable key: `a-z0-9-`, 3 to 64 characters. Never reused, even after a removal. |
| `kind` | yes | `git`, `release-zip` or `distro` |
| `url` | yes | https URL of the repository or project page. `git`: the clone URL's web form. |
| `license` | yes | The SPDX expression the reviewer expects (section 4). A different result from the pipeline sends the family to review. |
| `notes` | yes | One or two sentences: why this is the canonical upstream (section 5). |
| `paths` | no | Globs, relative to the repository (or archive) root, of the font files to take. Default: every `.ttf` and `.otf` file. |
| `exclude` | no | Globs of paths to leave out (sources, tests, hinted duplicates). |

Fields per kind:

| `kind` | Fields | Pin |
|---|---|---|
| `git` | `commit` (40 hex) and, when the release has one, `tag` | The commit is the pin. A tag is recorded for people; the pipeline checks that it still points at `commit` and stops when it doesn't. |
| `release-zip` | `tag`, `asset` (file name), `asset_sha256` | The archive's hash. `zip`, `tar.gz`, `tar.xz` and `tar.bz2` are read. The archive supplies the font files; the repository at `tag` (fetched shallow) supplies the licence and notice files the archive lacks. |
| `distro` | `distro` (`debian`, `fedora` or `ctan`), `package`, `version`, `archive_url`, `archive_sha256` | The source archive's hash. Debian and Fedora: the upstream tarball the package is built from, not the binary package. |

A pin changes only in a commit that changes the allowlist. A new pin of an upstream is a pull request of its own, listing the manifests it changes.

Archives are read, never run. The pipeline rejects members with absolute or `..` paths and links, and caps the unpacked size and member count.

## 3. Family manifest (`families/<slug>.json`)

`<slug>` is the family name in ASCII lower case, with every run of characters outside `a-z0-9` replaced by `-`. A slug is unique; a collision is resolved by a reviewer, who sets the slug and the `family` name, and the pipeline never merges two families. The generator fails on two manifests whose `family` is equal ignoring case.

A family is the font files that share a typographic family name (name ID 16, else ID 1). Files with equal sha256 are one file.

Keys are sorted, indentation is two spaces, and `files` is sorted by `path`.

```json
{
  "schema": 1,
  "family": "Example Sans",
  "slug": "example-sans",
  "designer": "A. Designer",
  "categories": ["SANS_SERIF"],
  "primary_script": "Latn",
  "version": "2.000",
  "copyright": "Copyright 2024 The Example Sans Project Authors (https://example.org)",
  "reserved_names": ["Example Sans"],
  "license": {
    "spdx": "OFL-1.1",
    "file": {"path": "OFL.txt", "sha256": "…", "size": 4382, "source": "repository at tag"},
    "name_table": {"id13": "This Font Software is licensed under the SIL Open Font License, Version 1.1.", "id14": "https://openfontlicense.org"},
    "agree": true
  },
  "notice_files": [
    {"path": "FONTLOG.txt", "sha256": "…", "size": 2210, "kind": "fontlog"}
  ],
  "upstream": {
    "allowlist": "example-foundry-sans",
    "kind": "release-zip",
    "url": "https://github.com/example/sans",
    "tag": "v2.0",
    "commit": null,
    "asset": "ExampleSans-2.0.zip",
    "asset_sha256": "…"
  },
  "retrieved": "2026-12-15",
  "review": {"state": "accepted", "by": "auto", "date": "2026-12-15", "rules": 2, "reasons": []},
  "files": [
    {
      "path": "fonts/ttf/ExampleSans-Regular.ttf",
      "sha256": "…",
      "size": 123456,
      "style": "normal",
      "weight": 400,
      "axes": [],
      "postscript": ["ExampleSans-Regular"],
      "fstype": 0,
      "cmap": "20-7e,a0-17f"
    }
  ]
}
```

### Family fields

| Field | Type | Meaning |
|---|---|---|
| `schema` | number | `1` |
| `family`, `slug` | string | The name the index shows; the file's slug |
| `designer` | string | Name ID 9 of the first file; a reviewer MAY correct it. Empty when unknown. |
| `categories` | string array | `SANS_SERIF`, `SERIF`, `DISPLAY`, `HANDWRITING`, `MONOSPACE`. The pipeline proposes from OS/2 panose and `post.isFixedPitch`; a reviewer sets the final value. |
| `primary_script` | string | ISO 15924 code of the family's own script |
| `version` | string | Name ID 5 of the first file, without the `Version ` prefix; part of the identity in section 7 |
| `copyright` | string | Name ID 0 of the first file, verbatim. A file whose ID 0 differs carries its own `copyright`. |
| `reserved_names` | string array | The Reserved Font Names the licence notice declares. Empty when none. |
| `license` | object | See below |
| `notice_files` | array | Files shipped beside the fonts that the licence or the authors ask to keep: `NOTICE` (`kind` `notice`), `FONTLOG` (`fontlog`), `AUTHORS` and `CONTRIBUTORS` (`authors`). Each has `path`, `sha256`, `size`, `kind`, and for a `release-zip` upstream `source` as in `license.file`. |
| `upstream` | object | The allowlist entry's `id` as `allowlist`, plus a copy of its `kind`, `url`, pin fields (`tag`, `commit`, `asset`, `asset_sha256`, `distro`, `package`, `archive_url`, `archive_sha256`) so a manifest stands alone. Pin fields that don't apply to the kind are `null` or absent. |
| `retrieved` | string | `YYYY-MM-DD`, the day the files were fetched and hashed |
| `review` | object | See below |
| `files` | array | See below |

`license`:

| Field | Meaning |
|---|---|
| `spdx` | SPDX expression the checks arrived at (section 4). `LicenseRef-` for a licence SPDX has no id for. |
| `file` | The licence file: `path` in the upstream tree or archive, `sha256`, `size`. It MUST exist at the pin. For a `release-zip` upstream, also `source`: `zip` when the archive holds the file, `repository at tag` when it comes from the repository at the entry's tag (`path` is then relative to that repository). The archive's own file is preferred. |
| `name_table` | Name IDs 13 and 14 of the first file, verbatim; a key is absent when the font lacks that name |
| `agree` | `true` only when the three sources of section 4 agree; `false` when the name table names no licence, even if the family is accepted under that rule |

`review`:

| Field | Meaning |
|---|---|
| `state` | `accepted`, `review` or `rejected` |
| `by` | A reviewer's GitHub login, or `auto` when the pipeline accepted the family because every rule of section 4 passed |
| `date` | `YYYY-MM-DD` |
| `rules` | The version of the section 4 rules the decision used |
| `reasons` | Short codes for why the state isn't a plain `accepted`: `license-class-review`, `license-mismatch`, `name-table-license-missing`, `fstype`, `no-license-file`, `format`, `file-name`, `provenance`, `ots-rejected`, and `other` with a `note`. Empty for an auto-accepted family, except `name-table-license-absent`, which is recorded on an accepted family (section 4). |

Only the pipeline sets `auto`. A family in `review` or `rejected` stays in `families/` so the decision is on record and a later run doesn't fetch it again; only `accepted` families reach the index. A `rejected` decision that is a removal also needs a tombstone (section 6).

### File fields

Everything the font index needs from a file, so that the index generator reads no font bytes.

| Field | Type | Meaning |
|---|---|---|
| `path` | string | Path in the upstream repository or archive |
| `sha256`, `size` | string, number | Of the unmodified file as upstream publishes it |
| `style` | string | `normal` or `italic` |
| `weight` | number | CSS weight of the default instance, from OS/2 `usWeightClass` (variable: the `wght` default) |
| `width` | number | Optional: CSS font-stretch percentage when not 100 |
| `axes` | array | `fvar` axes, `{"tag","min","max"}`; empty for a static font |
| `instances` | array | Optional: `fvar` named instances, `{"name","coordinates"}` as in the index format |
| `postscript` | string array | Name ID 6 and, for a variable font, each named instance's PostScript name, by the index format's rules |
| `fstype` | number | OS/2 `fsType`, verbatim |
| `cmap` | string | Unicode character map as canonical sorted hex ranges (`20-7e,a0-17f`). The generator derives the family's languages, scripts and preview text from it. |
| `copyright` | string | Optional: name ID 0 when it differs from the family's |

Accepted formats are `.ttf` and `.otf`, one face per file. Font collections, WOFF and WOFF2, Type 1 and bitmap fonts are recorded as `reasons: ["format"]` and not taken.

## 4. Acceptance rules

### Licence classes

SPDX identifiers are used; the mirror's names for the rest are listed.

| Class | Licences |
|---|---|
| ALLOW | `OFL-1.1`, `Apache-2.0`, `MIT`, `Ubuntu-font-1.0` (the Ubuntu Font Licence, UFL), `CC0-1.0` or an explicit public-domain dedication (`LicenseRef-Public-Domain`: a statement that the author dedicates the font to the public domain, quoted in the licence file), `Bitstream-Vera`, `LicenseRef-DejaVu` (DejaVu's Bitstream Vera-derived licence), `CC-BY-4.0` |
| REVIEW | IPA Font Licence (`IPA`), Arphic Public License (`LicenseRef-Arphic`), GUST Font Licence and LPPL (`LPPL-1.3c`, `LicenseRef-GUST-Font`), GPL with a font exception (`GPL-2.0-or-later WITH Font-exception-2.0`), public domain without a grant, any combination of licences, any licence not listed |
| DENY | `CC-BY-SA-*`, `CC-BY-ND-*`, `CC-BY-NC-*` and other non-commercial or no-derivatives terms, files patched by Nerd Fonts, personal-use, freeware and shareware terms, no licence found, licence unknown |

Notes:

- `CC-BY-4.0` is accepted only with its attribution kept: `copyright` and the licence file are shipped and shown with the font.
- `Apache-2.0` families ship their `NOTICE` file; the generator carries it.
- Nerd Fonts' patched files are DENY. The original fonts they patch are taken from the originals' own upstreams.
- A class of REVIEW or DENY for one file makes the family that class.

### Agreement

A family is `accepted` only when all three sources name the same licence:

1. The upstream's licence file, matched to a known licence text (the normalised text, with copyright lines and Reserved Font Name clauses removed).
2. The font's name table: ID 13 (licence description) or ID 14 (licence URL) mapped to a licence by its text or URL. The licence in ID 0 (copyright notice) does not count. When both IDs 13 and 14 are absent, the name table names no licence (see "Name table without a licence" below).
3. The OS/2 `fsType` of every file: `0` (installable embedding) or `8` (editable embedding). `2` (restricted licence embedding) is DENY. Any other value goes to review: `4` (preview and print embedding) and the no-subsetting bit `0x100` contradict a free licence or block the mirror's preview subsets. All files of a family MUST have the same `fsType`; a family that mixes values goes to review.

Any disagreement (a different licence in the three, a licence file that matches no known text, or a licence the allowlist entry did not expect) sets `state` to `review` with the reasons. Files in a family under different licences are two families.

#### Name table without a licence

Many OFL fonts carry no name ID 13 or 14. Such a family is accepted automatically (`review.by` `auto`) when all of these hold:

- the upstream licence file matches a licence of the ALLOW class, and it is the licence the allowlist entry's `license` expects;
- the name table's copyright (ID 0) is not empty;
- the `fsType` rule above passes for every file.

The family's `reasons` then holds `name-table-license-absent`, so a later audit can find these families, and `license.agree` is `false`. If any of the conditions fails, the family goes to review with `name-table-license-missing`. IDs 13 or 14 that are present and name a different licence than the licence file send the family to review as before (`license-mismatch`).

#### Rules version

This is version 2 of the rules. Every manifest's `review.rules` holds the version its decision used; a run under a newer version rewrites the manifests it is asked for.

Further checks, any failure sending the family to review:

- The name table's copyright (ID 0) is not empty.
- A Reserved Font Name the licence declares is recorded in `reserved_names`.
- Every font file's own name is one the suite's font store can write (craft-libs' `safe_file_name`): ASCII letters, digits, `_-[],.+()&#~` and spaces inside the name, at most 200 bytes, not starting or ending with `.` or a space. Folder names in the path are not checked. A file that fails sends its family to review with `file-name`; the store would leave the file out, and the reviewer can exclude it with the entry's `exclude`.
- The licence file exists at the pin beside the font files, or above them in the same upstream tree. For a `release-zip` upstream whose archive has none, it is the repository's file at the entry's `tag`, at the repository root; when the repository can't be fetched at that tag, the family goes to review with `provenance` instead of being rejected for a missing file. A font whose licence text is only in its name table has no licence file and is not accepted.

### Font validity

Every listed file passes the OpenType Sanitizer (OTS), the validator browsers use. A file OTS refuses is left out of its manifest and recorded in `reports/ots-rejected.tsv` (sha256, family, path, OTS error, OTS version), and a later run keeps it out. A family left with no font file goes to `review` with the reason `ots-rejected`. OTS warnings that still sanitize the file do not exclude it.

### Unmodified files

The mirror stores and serves the file as upstream publishes it. It does not convert, subset, instance, rename or re-hash a font. This keeps OFL Reserved Font Names intact and makes every file an Original Version. The mirror service's preview subsets are separate files, made under the renaming rules in the service's architecture notes, and the stored copy is not touched.

Every font ships with its licence text: the licence file, and the `notice_files`, are stored beside it and installed with it.

### Review

`review` is resolved by a person, who sets `accepted` or `rejected` with their login, the date and the reasons. A person's `accepted` for a REVIEW-class licence names that licence in `license.spdx`. A new REVIEW-class licence added to ALLOW is a change to this section.

## 5. Provenance

Order of preference for where a font comes from:

1. The author's or foundry's own repository or release.
2. A distribution's or CTAN's source package, when the author publishes nothing usable.

Sharing sites (Font Squirrel, dafont, FontSpace, Fontshare, 1001fonts), and repackagers (Fontsource, Bunny Fonts, npm and similar packages) are discovery leads only. A lead is followed to the author's upstream, which is then added to the allowlist; the lead itself is never a source. Fontshare's licence also forbids hosting the files, and Open Foundry is a showcase that links to projects.

A font is rejected when its upstream cannot be named, its licence cannot be verified at the pin, or the upstream is a copy of another project's work that the copier has no right to relicense. The allowlist `notes` field records the check.

## 6. Removal (`removed.toml`)

```toml
schema = 1

[[removed]]
id = "family:example-sans"
reason = "license-withdrawn"
date = "2026-12-15"
note = "Author moved the family to a non-free licence."
```

Sorted by `id`. The `id` is one of:

- `family:<slug>`: the family, whatever files it has later;
- `file:<sha256>`: one file;
- `upstream:<allowlist id>`: everything from that upstream.

`reason` is one of `license-withdrawn`, `takedown`, `license-mismatch`, `quality` or `other`. `date` is `YYYY-MM-DD`. `note` is optional and is public text.

A tombstone is permanent. The pipeline reads the file first and does not fetch, hash or add anything it matches, even when a new release changes the hashes. A removal deletes the family's manifest. Tombstones are lifted only by a commit that deletes the entry, with a reason in its message.

The index generator leaves every tombstoned family and file out. The pipeline also writes `removed.json`, a sorted list of the sha256 of every file a tombstone names or its manifest held at removal. The mirror service deletes those files and answers `410` for them, even though a content-addressed store otherwise keeps old hashes for old clients.

## 7. Duplicates

The mirror is its own source. It compares nothing against Google Fonts, Noto or any other index: the same family, even the same file, may be in several sources.

Inside the mirror, a font's identity is its upstream, its version and its file hash:

- The same `sha256` in two manifests is one file. The earlier allowlist entry (`id` order) keeps it, and the second occurrence is left out and noted in the pipeline report.
- A new pin of an upstream replaces the family's manifest in place: same slug, new `version`, `retrieved` and file hashes. Old files stay in the service's store for clients that pinned an older index.
- Two manifests with the same family name are two candidates. Names are compared without case, spaces and punctuation. Only one is `accepted`; the others are set to `review` with the reason `duplicate-family-name`, and a reviewer may pick another. The pipeline does not choose by name; the clean-up that follows a run chooses by this rule, which uses the first difference in this order:
  1. The upstream is the family's own repository: its repository name equals the family name (tier 0), then contains it or is contained in it (tier 1), then neither (tier 2). Lower is better.
  2. The newer `version`, compared as a dotted number from its start (`2.001` is newer than `2.000`; a version with no leading number is oldest).
  3. The earlier entry in `allowlist.toml` (its `id` order); an upstream no longer in the allowlist comes last.
  4. A slug without `--` before one with it, then the slug in alphabetical order.

  `reports/duplicate-names.tsv` lists each moved family with the manifest kept.

## 8. The index generator

`craft-font-index` gains a `mirror` command: `craft-font-index mirror --manifests <dir> --out indexes/artcraft-fonts.json`. It reads `families/` only, fetches nothing, and writes an index in the format of the [craft-font-index README](https://github.com/storytold/craft-font-index) (schema 1.2, with the additions below as 1.3). Only `accepted` families, and none that a tombstone matches, are listed.

The source is **`artcraft-fonts`**, shown as **Craft Fonts**. (Existing ids name a repository, `google/fonts`, or an organisation, `notofonts`; the mirror has no single repository, so it gets a plain id.)

### Top level

| Index field | Value |
|---|---|
| `source`, `source_info.id` | `artcraft-fonts` |
| `source_info.name` | `Craft Fonts` |
| `source_info.homepage` | `https://fonts.artcraft.build` |
| `source_info.curated` | `true` |
| `commit` | The commit of this repository the index was generated from |
| `source_info.file_urls` | The mirror, then the GitHub templates (see "File URLs") |
| `languages`, `scripts`, `samples` | As the other generators: from the gflanguages data and the files' `cmap` |

### Family

| Index field | From the manifest |
|---|---|
| `family` | `family` |
| `source` | `artcraft-fonts` |
| `designer` | `designer` |
| `categories` | `categories` |
| `subsets` | `[]` |
| `languages`, `scripts` | Languages whose base exemplar characters are all in the union of the files' `cmap` plus the scripts of those languages and `primary_script` |
| `license` | `OFL-1.1` → `OFL`; `Apache-2.0` → `APACHE2`; `Ubuntu-font-1.0` → `UFL`; others as the table below |
| `license_spdx` | `license.spdx` (1.3) |
| `license_path` | `null` |
| `license_file` | `license.file` (without `source`), with `repo` and `ref` when it isn't in the family's repository at its ref; a file with `source` `zip` is in the archive and has no URL upstream |
| `tags` | `curation.toml`, else the category's bare tag, as the README's Tags rules |
| `copyright` | `copyright` |
| `reserved_names` | `reserved_names` |
| `notice_file` | The `notice_files` entry of `kind` `notice`, if any |
| `extra_files` | The other `notice_files` (1.3) |
| `upstream` | `upstream.url` |
| `sample_script` | By the README's "Preview text" steps, from the files' `cmap` |
| `repo`, `ref` | GitHub `owner/name` of `upstream.url` and its `commit` (`git`) or `tag` (`release-zip` on GitHub). Absent for other hosts, which use `file_urls`. |
| `files` | The manifest's `files`, as below |

New `license` values: `MIT`, `CC0` (also for a public-domain dedication), `CC-BY`, `BITSTREAM-VERA`, `DEJAVU`; `license_spdx` carries the exact expression, and a REVIEW-class licence a person accepted keeps its own value (`IPA`, `LPPL`, ...) uppercased from the SPDX id. A client that does not know a value shows it as written.

### File

| Index field | From the manifest |
|---|---|
| `path`, `size`, `sha256`, `style`, `weight`, `width`, `axes`, `postscript`, `instances` | The same fields |
| `list_instance`, `sample_script`, `sample_text` | Computed as in the README from `instances`, `style` and `cmap` |
| `archive` | 1.3, optional: `{"url","sha256","size","member"}` for a `release-zip` or `distro` file. `member` is the file's `path` in the archive; `url` and `sha256` are `upstream.asset` (resolved) and `asset_sha256`, or `archive_url` and `archive_sha256`. |

`fstype` and per-file `copyright` stay in the manifest.

### Format 1.3

The new fields are optional additions, so this is a minor version of the same schema:

- `license_spdx` (family), `extra_files` (family), `archive` (file);
- `file_urls` (family or file, optional): URL templates that replace the source's list for that entry, for upstreams that aren't on GitHub (`https://gitlab.com/{repo}/-/raw/{ref}/{path}`) or release assets (`https://github.com/{repo}/releases/download/{ref}/{path}`);
- the template variable `{sha256}`, filled with the file's `sha256`, so the source's templates can start with the mirror: `https://fonts.artcraft.build/v1/files/{sha256}`. Licence and notice files use `https://fonts.artcraft.build/v1/licences/{sha256}`.

A file that has `archive` has no per-file URL upstream: a client gets it from the mirror, or downloads the archive, checks `archive.sha256`, and unpacks `member`. Clients compile in the `sha256` of one `sources.json`, so a client that doesn't know 1.3 never sees this index. A client still checks size, sha256 and font parsing before it writes a file.

The craft-font-index README, `sources.json` and tests change in the pull request that adds the command; this specification fixes the mapping.

## 9. The mirror service

The mirror service ([storytold/font-preview-service](https://github.com/storytold/font-preview-service), its architecture notes, section 1 "Sync, pinning and checks") reads `sources.json`, then every index it lists, and fetches each file from the index's URL templates. The bytes are not in git, so the index entries carry what the sync job needs to find and check them:

1. For a file on a supported host: the URL templates, `repo`, `ref` and `path`, or the entry's own `file_urls`.
2. For a file in an archive: `archive` with `url`, `sha256`, `size` and `member`. The job fetches each archive once, checks its sha256, unpacks the members it needs (no links, no paths outside the archive, capped size) and checks each file's sha256 and size.
3. For every file, its `sha256` and `size`, and for the licence and notice files theirs too.

The job stores each file under its sha256 and its licence beside it, served at `/v1/files/{sha256}` and `/v1/licences/{sha256}`. A file whose hash differs from the index is dropped and reported; the job never stores a modified copy of a font in place of a published one.

The job also reads this repository's `removed.json` and deletes what it lists.

## 10. Pipeline

The scripts in this repository (separate pull requests) turn an allowlist entry into a manifest:

1. Fetch the upstream at its pin into an empty directory, and check the commit, the tag and the archive's hash. A `release-zip` upstream also gets its repository fetched at `tag`, shallow, into a second directory that is read for licence and notice files only.
2. Find the font files by `paths` and `exclude`; hash them; read name, OS/2, `fvar`, `head` and `cmap` tables with a font parser. Nothing from the fetched tree is executed.
3. Find the licence and notice files, hash them and match the licence text.
4. Apply section 4 and write the manifest.
5. Compare with `removed.toml` before any of this, and again before writing.

A run changes only the manifests of the entries it was asked for.
