# Full allowlist run

Upstreams in allowlist: 1678; processed: 1677; not processed: 1 ['fontrevival-font-revival']

Families seen in reports: 4872 (accepted 3676, review 1023, rejected 173)

Manifests in families/: 4890; font bytes they name: 26.27 GB (accepted only: 21.13 GB); files: 52777

## By source host

- github.com: accepted 3660, no-families 471, rejected 173, review 1018, upstreams 1648
- gitlab.com: accepted 11, no-families 8, review 5, upstreams 23
- codeberg.org: accepted 3, no-families 1, upstreams 4
- gitlab.gnome.org: accepted 2, no-families 1, upstreams 2

## Upstream errors (no manifests)


## Review and rejection reasons (families)

- accepted / name-table-license-absent: 1327
- review / name-table-license-absent: 523
- review / license-mismatch: 499
- review / fstype: 431
- review / other: 370
- rejected / license-mismatch: 95
- rejected / name-table-license-absent: 86
- rejected / fstype: 63
- rejected / license-class-review: 56
- review / name-table-license-missing: 40
- rejected / name-table-license-missing: 33
- rejected / provenance: 33
- rejected / no-license-file: 29
- rejected / other: 28
- review / license-class-review: 8

## Largest families by bytes

- Chiron Sung HK Text (chiron-sung-hk-text, accepted): 839.2 MB in 32 files
- Chiron Sung HK (chiron-sung-hk, accepted): 825.7 MB in 32 files
- Noto Serif CJK JP (noto-serif-cjk-jp--googlefonts-noto-cjk, accepted): 285.1 MB in 9 files
- Noto Serif CJK SC (noto-serif-cjk-sc--googlefonts-noto-cjk, accepted): 284.8 MB in 9 files
- Noto Serif CJK TC (noto-serif-cjk-tc--googlefonts-noto-cjk, accepted): 284.8 MB in 9 files
- Noto Serif CJK KR (noto-serif-cjk-kr--googlefonts-noto-cjk, accepted): 284.8 MB in 9 files
- Noto Serif CJK HK (noto-serif-cjk-hk, accepted): 284.7 MB in 9 files
- Chiron Sung HK VF (chiron-sung-hk-vf, accepted): 268.0 MB in 4 files
- IBM Plex Sans SC (ibm-plex-sans-sc, accepted): 247.0 MB in 32 files
- Source Han Mono (source-han-mono, accepted): 241.9 MB in 14 files
- Source Han Mono SC (source-han-mono-sc, accepted): 241.5 MB in 14 files
- Source Han Mono TC (source-han-mono-tc, accepted): 241.4 MB in 14 files
- Source Han Mono K (source-han-mono-k, accepted): 241.4 MB in 14 files
- Source Han Mono HC (source-han-mono-hc, accepted): 241.3 MB in 14 files
- Bmono (bmono, accepted): 192.7 MB in 54 files
- Noto Sans CJK JP (noto-sans-cjk-jp--googlefonts-noto-cjk, accepted): 182.6 MB in 9 files
- Noto Sans CJK SC (noto-sans-cjk-sc--googlefonts-noto-cjk, accepted): 182.3 MB in 9 files
- Noto Sans CJK TC (noto-sans-cjk-tc--googlefonts-noto-cjk, accepted): 182.3 MB in 9 files
- Noto Sans CJK KR (noto-sans-cjk-kr--googlefonts-noto-cjk, accepted): 182.2 MB in 9 files
- Noto Sans CJK HK (noto-sans-cjk-hk, accepted): 182.2 MB in 9 files
- JidouKaisatsuC (jidoukaisatsuc, accepted): 173.3 MB in 3 files
- 內海字體 (family-92bf5a33, accepted): 171.4 MB in 5 files
- Noto Serif (noto-serif--googlei18n-noto-fonts, accepted): 165.9 MB in 364 files
- 內海字體JP (jp, accepted): 164.0 MB in 5 files
- Noto Serif CJK JP (noto-serif-cjk-jp, accepted): 163.8 MB in 7 files

## Licence mismatches
184 families whose licence found by the checks differs from the allowlist's expected licence; list in license-mismatches.tsv.

- expected MIT, found OFL-1.1: 61
- expected OFL-1.1, found LicenseRef-Personal-Use AND OFL-1.1: 25
- expected OFL-1.1, found LicenseRef-Personal-Use: 18
- expected Apache-2.0 AND MIT AND OFL-1.1, found MIT: 13
- expected OFL-1.1, found MIT: 12
- expected Apache-2.0, found OFL-1.1: 12
- expected MIT, found Apache-2.0: 8
- expected OFL-1.1, found OFL-1.1 AND Apache-2.0: 5
- expected MIT, found LicenseRef-Personal-Use AND OFL-1.1 AND GPL-2.0-or-later WITH Font-exception-2.0: 3
- expected OFL-1.1, found Apache-2.0: 3
- expected MIT, found LicenseRef-Personal-Use AND GPL-2.0-or-later WITH Font-exception-2.0: 2
- expected Apache-2.0 AND CC0-1.0, found Apache-2.0: 2
- expected Apache-2.0 AND OFL-1.1, found OFL-1.1: 2
- expected MIT, found OFL-1.1 AND CC-BY-4.0: 2
- expected MIT, found CC-BY-4.0: 2

## Not processed

- fontrevival-font-revival: the fetch and check timed out twice (7 and 25 minutes). It is the upstream that stalled batch 007. No manifests; needs a look at the repository's size.

## Run notes

- Slug collisions: 391 family names were produced by more than one upstream (mostly forks). The first pass overwrote manifests; the tool now keeps both, storing the later one as `<slug>--<upstream id>`, and the affected upstreams were run again. Non-ASCII family names get `family-<hash8>` slugs. A reviewer decides which of two same-named families is canonical (SPEC section 3).
- googlefonts-noto-cjk needed more than 7 minutes (finished within 25).
