#!/usr/bin/env python3
"""Merge the font-repository measuring lists into allowlist.toml (docs/SPEC.md section 2).

Run with `python3 -I scripts/build_allowlist.py --input-dir DIR --cache-dir DIR`.

Input (TSV files in --input-dir): github.tsv, debian-fedora.tsv, fontsource-sil-noto.tsv.
Output (repository root, or --out-dir):
  allowlist.toml     ALLOW upstreams on GitHub, GitLab or Codeberg, pinned to a commit (and tag)
  unpinned.toml      ALLOW upstreams that could not be pinned, with the reason
  review-queue.toml  upstreams with a REVIEW class or a licence conflict between lists
The report (counts before and after de-duplication) goes to stdout.

Pinning uses `gh api graphql` (authenticated) for GitHub, in batches, and the public
REST APIs of GitLab and Codeberg, with a pause between calls. Answers are cached in
--cache-dir, so a rerun asks nothing it already knows.
"""
import argparse
import csv
import json
import re
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

SCHEMA = 1
BATCH = 40
PAUSE = 1.0

# Hosts whose repositories the pipeline can fetch with `git`.
GIT_HOSTS = {
    "github.com": "github",
    "api.github.com": "github",
    "gitlab.com": "gitlab",
    "gitlab.gnome.org": "gitlab",
    "codeberg.org": "codeberg",
}
HOST_PREFIX = {"github": "", "gitlab": "gitlab-", "codeberg": "codeberg-"}

# Sharing sites, repackagers and catalogues: leads only (SPEC section 5).
SHARING = (
    "fontsquirrel.com", "dafont.com", "fontspace.com", "fontshare.com", "1001fonts.com",
    "1001freefonts.com", "fontsarena.com", "fonts.google.com", "fonts.bunny.net",
    "fontsource.org", "npmjs.com", "openfoundry.com", "open-foundry.com", "fontesk.com",
    "behance.net", "dribbble.com", "fontlibrary.org", "openfontlibrary.org",
    "urbanfonts.com", "fontstruct.com", "fontget.com", "freefontsdownload.net",
)
# Repositories that are collections or repackagers, not an upstream.
SKIP_REPOS = {"google/fonts", "fontsource/fontsource", "fontsource/font-files"}
# Repositories that are tooling or patched fonts, not original fonts.
TOOLING = re.compile(
    r"(nerd-?fonts?|font-?awesome|iconfont|icon-?font|fontforge|fonttools|font-?bakery|"
    r"fontmake|glyphs?-?(app|tools|scripts)|nuxt|webfont|font-?loader|font-?face-?observer|"
    r"css-?font|font-?picker|font-?finder|font-?manager|google-?fonts-?(api|downloader))",
    re.I,
)
ALLOWED_LICENSES = {
    "OFL-1.1", "Apache-2.0", "MIT", "Ubuntu-font-1.0", "CC0-1.0", "Bitstream-Vera",
    "CC-BY-4.0", "LicenseRef-Public-Domain", "LicenseRef-DejaVu",
}
SOURCE_ORDER = ["github", "sil-github", "notofonts", "fontsource", "debian", "fedora"]
ID_RE = re.compile(r"[^a-z0-9]+")


def read_tsv(path):
    with open(path, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f, delimiter="\t"))


def load_rows(input_dir):
    """Yield one dict per input row: source, key, url, cls, spdx."""
    rows = []
    for r in read_tsv(Path(input_dir) / "github.tsv"):
        rows.append(dict(source="github", key=r["repo"], url="https://github.com/" + r["repo"],
                         cls=r["class"], spdx=r["spdx"]))
    for r in read_tsv(Path(input_dir) / "debian-fedora.tsv"):
        rows.append(dict(source=r["source"].split("(")[0], key=r["package"], url=r["upstream_url"],
                         cls=r["class"], spdx=r["spdx"]))
    for r in read_tsv(Path(input_dir) / "fontsource-sil-noto.tsv"):
        rows.append(dict(source=r["source"], key=r["id"], url=r["upstream_url"],
                         cls=r["class"], spdx=r["spdx"]))
    return rows


def normalise(url):
    """Return (kind, host_kind, path) or (None, reason, None).

    path is `owner/repo` (GitLab: the full group path). Strips scheme variants, `www.`,
    `.git`, `/tags`, `/releases`, tree paths, query and fragment.
    """
    url = (url or "").strip()
    if not url:
        return None, "no-url", None
    if not re.match(r"https?://", url, re.I):
        return None, "not-http", None
    u = urllib.parse.urlsplit(url)
    host = (u.hostname or "").lower()
    if host.startswith("www."):
        host = host[4:]
    if any(host == s or host.endswith("." + s) for s in SHARING):
        return None, "sharing-site", None
    kind = GIT_HOSTS.get(host)
    if kind is None:
        return None, "not-a-git-host", None
    parts = [p for p in u.path.split("/") if p]
    if host == "api.github.com":
        if len(parts) < 3 or parts[0] != "repos":
            return None, "bad-url", None
        parts = parts[1:]
    if kind == "gitlab":
        stop = {"-", "tags", "releases", "tree", "blob", "raw", "archive", "issues", "wikis"}
        keep = []
        for p in parts:
            if p in stop:
                break
            keep.append(p)
        parts = keep
    else:
        parts = parts[:2]
    if len(parts) < 2:
        return None, "no-repository", None
    parts[-1] = re.sub(r"\.git$", "", parts[-1])
    path = "/".join(parts)
    if not all(re.fullmatch(r"[A-Za-z0-9._-]+", p) for p in parts):
        return None, "bad-url", None
    if kind == "github" and path.lower() in SKIP_REPOS:
        return None, "collection-repo", None
    return kind, host, path


def licence_set(spdx):
    toks = {t.strip() for t in re.split(r"[;]| AND ", spdx or "") if t.strip()}
    return frozenset("MIT" if t == "mit" else t for t in toks)


def merge_rows(rows):
    """Group rows by upstream key. Returns (groups, dropped Counter, stats)."""
    groups = {}
    dropped = Counter()
    for r in rows:
        if r["cls"] not in ("ALLOW", "REVIEW"):
            dropped["class-" + (r["cls"] or "none").lower()] += 1
            continue
        kind, host, path = normalise(r["url"])
        if kind is None:
            dropped[host] += 1
            continue
        if TOOLING.search(path):
            dropped["tooling"] += 1
            continue
        key = (kind, host if kind == "gitlab" else kind, path.lower())
        g = groups.setdefault(key, dict(kind=kind, host=host, path=path, rows=[]))
        g["rows"].append(r)
    return groups, dropped


def make_id(kind, path):
    base = HOST_PREFIX[kind] + ID_RE.sub("-", path.lower()).strip("-")
    base = base[:64].rstrip("-")
    if len(base) < 3:
        base = (base + "-font")[:64]
    return base


def classify(g):
    """Return (state, license, reasons) for a group."""
    classes = {r["cls"] for r in g["rows"]}
    sets = {licence_set(r["spdx"]) for r in g["rows"]}
    sets.discard(frozenset())
    reasons = []
    if "REVIEW" in classes:
        reasons.append("license-class-review")
    # Lists disagree when one licence set is not a superset of every other one that
    # names a single licence (debian lists "OFL-1.1;CC0-1.0" where GitHub says "OFL-1.1").
    if len(sets) > 1:
        union = frozenset().union(*sets)
        if not any(s == union for s in sets):
            reasons.append("license-conflict")
    # Prefer the source that reads the licence file itself.
    order = {s: i for i, s in enumerate(SOURCE_ORDER)}
    best = sorted(g["rows"], key=lambda r: order.get(r["source"], 99))
    chosen = next((licence_set(r["spdx"]) for r in best if licence_set(r["spdx"])), frozenset())
    lic = " AND ".join(sorted(chosen)) if chosen else "unknown"
    if "ALLOW" in classes and not chosen <= ALLOWED_LICENSES:
        reasons.append("license-not-allowed")
    return ("review" if reasons else "allow"), lic, reasons


def provenance(g):
    by = defaultdict(list)
    for r in g["rows"]:
        by[r["source"]].append(r["key"])
    parts = []
    for s in sorted(by, key=lambda s: (SOURCE_ORDER.index(s) if s in SOURCE_ORDER else 99, s)):
        names = sorted(set(by[s]))
        if s == "github":
            parts.append(s)
        else:
            parts.append("%s (%s)" % (s, ", ".join(names[:3]) + (", ..." if len(names) > 3 else "")))
    return parts


def assign_ids(groups):
    used = {}
    for key in sorted(groups):
        g = groups[key]
        base = make_id(g["kind"], g["path"])
        cand, n = base, 2
        while cand in used:
            cand = (base[: 62 - len(str(n))] + "-" + str(n)).rstrip("-")
            n += 1
        used[cand] = key
        g["id"] = cand


# ---- pinning ------------------------------------------------------------------------

def gh_graphql(query):
    p = subprocess.run(["gh", "api", "graphql", "-f", "query=" + query],
                       capture_output=True, text=True, timeout=180)
    out = p.stdout.strip()
    if not out:
        raise RuntimeError("gh api graphql failed: " + p.stderr.strip()[:200])
    return json.loads(out)


GQL_FIELDS = """
  nameWithOwner isFork isArchived isEmpty isPrivate
  defaultBranchRef { target { oid } }
  latestRelease { tagName tagCommit { oid } isPrerelease }
  refs(refPrefix: "refs/tags/", first: 1, orderBy: {field: TAG_COMMIT_DATE, direction: DESC}) {
    nodes { name target { oid ... on Tag { target { oid ... on Tag { target { oid } } } } } }
  }
"""


def pin_github(paths, cache):
    todo = [p for p in paths if "gh:" + p.lower() not in cache]
    for i in range(0, len(todo), BATCH):
        chunk = todo[i:i + BATCH]
        q = "query {" + " ".join(
            'r%d: repository(owner: "%s", name: "%s") {%s}' % ((j,) + tuple(p.split("/")) + (GQL_FIELDS,))
            for j, p in enumerate(chunk)) + " rateLimit { remaining cost resetAt } }"
        try:
            res = gh_graphql(q)
        except Exception as e:  # network or gh failure: leave uncached, report later
            print("batch failed:", e, file=sys.stderr)
            time.sleep(10)
            continue
        data = res.get("data") or {}
        rl = data.get("rateLimit") or {}
        for j, p in enumerate(chunk):
            node = data.get("r%d" % j)
            cache["gh:" + p.lower()] = node if node else {"missing": True}
        if rl.get("remaining", 5000) < 200:
            print("GraphQL budget low, stopping until", rl.get("resetAt"), file=sys.stderr)
            break
        print("pinned %d/%d (GraphQL remaining %s)" % (min(i + BATCH, len(todo)), len(todo),
                                                          rl.get("remaining")), file=sys.stderr)
        time.sleep(PAUSE)


def result_from_github(node):
    if node.get("missing"):
        return dict(error="repository not found")
    if node.get("isFork"):
        return dict(error="fork", canonical=node["nameWithOwner"])
    if node.get("isPrivate"):
        return dict(error="private")
    out = dict(canonical=node["nameWithOwner"], archived=bool(node.get("isArchived")))
    rel = node.get("latestRelease")
    if rel and rel.get("tagCommit") and not rel.get("isPrerelease"):
        out.update(tag=rel["tagName"], commit=rel["tagCommit"]["oid"])
        return out
    tags = (node.get("refs") or {}).get("nodes") or []
    if tags:
        t = tags[0]["target"]
        while t and "target" in t and t["target"]:
            t = t["target"]
        out.update(tag=tags[0]["name"], commit=t["oid"])
        return out
    head = (node.get("defaultBranchRef") or {}).get("target")
    if head:
        out.update(commit=head["oid"])
        return out
    out["error"] = "no commits"
    return out


def http_json(url):
    req = urllib.request.Request(url, headers={"User-Agent": "craft-font-mirror-allowlist",
                                               "Accept": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)


def pin_other(kind, host, path, cache):
    key = "%s:%s/%s" % (kind, host, path.lower())
    if key in cache:
        return
    q = urllib.parse.quote
    try:
        if kind == "gitlab":
            base = "https://%s/api/v4/projects/%s" % (host, q(path, safe=""))
            proj = http_json(base)
            time.sleep(PAUSE / 2)
            tags = http_json(base + "/repository/tags?per_page=1&order_by=updated&sort=desc")
            if proj.get("forked_from_project"):
                res = dict(error="fork")
            elif tags:
                res = dict(tag=tags[0]["name"], commit=tags[0]["commit"]["id"])
            else:
                br = http_json(base + "/repository/branches/" + q(proj["default_branch"], safe=""))
                res = dict(commit=br["commit"]["id"])
            res.setdefault("archived", bool(proj.get("archived")))
        else:  # codeberg (Gitea API)
            base = "https://%s/api/v1/repos/%s" % (host, path)
            proj = http_json(base)
            time.sleep(PAUSE / 2)
            tags = http_json(base + "/tags?limit=1")
            if proj.get("fork"):
                res = dict(error="fork")
            elif tags:
                res = dict(tag=tags[0]["name"], commit=tags[0]["commit"]["sha"])
            else:
                br = http_json(base + "/branches/" + q(proj["default_branch"], safe=""))
                res = dict(commit=br["commit"]["id"])
            res.setdefault("archived", bool(proj.get("archived")))
        res["canonical"] = path
    except urllib.error.HTTPError as e:
        res = dict(error="HTTP %d" % e.code)
    except Exception as e:
        res = dict(error=type(e).__name__)
    cache[key] = res
    time.sleep(PAUSE * 3)


# ---- output -------------------------------------------------------------------------

def q(s):
    return json.dumps(s, ensure_ascii=False)


def url_of(kind, host, path):
    return "https://%s/%s" % ("github.com" if kind == "github" else host, path)


def write_toml(path, header, tables):
    lines = header + [""]
    for t in tables:
        lines.append("[[%s]]" % t.pop("_table"))
        for k, v in t.items():
            lines.append("%s = %s" % (k, "[" + ", ".join(q(x) for x in v) + "]" if isinstance(v, list) else q(v)))
        lines.append("")
    Path(path).write_text("\n".join(lines).rstrip("\n") + "\n", encoding="utf-8")


def checked_dir(value, flag):
    """The directory `value`, resolved; it must lie under the working directory, the temp dir or this checkout."""
    path = Path(value).resolve()
    # The checkout is a base too: --out-dir defaults to it, whatever the working directory.
    bases = (Path.cwd().resolve(), Path(tempfile.gettempdir()).resolve(), Path(__file__).resolve().parent.parent)
    if not any(path.is_relative_to(b) for b in bases):
        sys.exit("%s %s: give a directory under the working directory, %s or %s" % (flag, value, bases[1], bases[2]))
    return path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--input-dir", required=True)
    ap.add_argument("--cache-dir", required=True)
    ap.add_argument("--out-dir", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--no-pin", action="store_true", help="skip the API calls (counts only)")
    args = ap.parse_args()
    input_dir = checked_dir(args.input_dir, "--input-dir")
    cache_dir = checked_dir(args.cache_dir, "--cache-dir")
    out = checked_dir(args.out_dir, "--out-dir")

    rows = load_rows(input_dir)
    by_src = Counter((r["source"], r["cls"]) for r in rows)
    groups, dropped = merge_rows(rows)
    assign_ids(groups)

    allow, review = [], []
    for g in groups.values():
        state, lic, reasons = classify(g)
        g["license"], g["reasons"] = lic, reasons
        (allow if state == "allow" else review).append(g)

    cache_path = cache_dir / "pins.json"
    cache_path.parent.mkdir(parents=True, exist_ok=True)
    cache = json.loads(cache_path.read_text()) if cache_path.exists() else {}

    pinned, unpinned = [], []
    if not args.no_pin:
        pin_github([g["path"] for g in allow if g["kind"] == "github"], cache)
        cache_path.write_text(json.dumps(cache))
        for g in allow:
            if g["kind"] != "github":
                pin_other(g["kind"], g["host"], g["path"], cache)
        cache_path.write_text(json.dumps(cache))
    seen = {}
    for g in sorted(allow, key=lambda g: g["id"]):
        if g["kind"] == "github":
            node = cache.get("gh:" + g["path"].lower())
            res = result_from_github(node) if node else dict(error="not fetched")
        else:
            res = cache.get("%s:%s/%s" % (g["kind"], g["host"], g["path"].lower())) or dict(error="not fetched")
        canon = res.get("canonical", g["path"])
        # A renamed repository may now equal another group's: keep the first.
        ck = (g["kind"], g["host"] if g["kind"] == "gitlab" else g["kind"], canon.lower())
        if "error" not in res and ck in seen:
            res = dict(error="duplicate of " + seen[ck])
        if "error" in res or "commit" not in res:
            unpinned.append((g, res.get("error", "no commit"), canon))
            continue
        seen[ck] = g["id"]
        pinned.append((g, res, canon))

    tables = []
    for g, res, canon in pinned:
        notes = "Listed by: %s." % "; ".join(provenance(g))
        if res.get("archived"):
            notes += " Repository is archived."
        t = dict(_table="upstream", id=g["id"], kind="git", url=url_of(g["kind"], g["host"], canon))
        if "tag" in res:
            t["tag"] = res["tag"]
        t["commit"] = res["commit"]
        t["license"] = g["license"]
        t["notes"] = notes
        tables.append(t)
    out.mkdir(parents=True, exist_ok=True)
    write_toml(out / "allowlist.toml",
               ["schema = %d" % SCHEMA], tables)

    write_toml(out / "unpinned.toml",
               ["# ALLOW upstreams that could not be pinned. Same fields as allowlist.toml minus the pin,",
                "# plus `reason`. Not read by the pipeline.", "schema = %d" % SCHEMA],
               [dict(_table="unpinned", id=g["id"], url=url_of(g["kind"], g["host"], canon),
                     license=g["license"], reason=why, sources=[p for p in provenance(g)])
                for g, why, canon in sorted(unpinned, key=lambda x: x[0]["id"])])

    write_toml(out / "review-queue.toml",
               ["# Upstreams a person decides on before they can enter allowlist.toml. Not read by the pipeline.",
                "schema = %d" % SCHEMA],
               [dict(_table="review", id=g["id"], url=url_of(g["kind"], g["host"], g["path"]),
                     license=g["license"], reasons=g["reasons"], sources=provenance(g))
                for g in sorted(review, key=lambda g: g["id"])])

    # Report
    print("Rows read:", len(rows))
    for (s, c), n in sorted(by_src.items()):
        print("  %-11s %-7s %5d" % (s, c or "-", n))
    print("Rows dropped before grouping (not ALLOW/REVIEW, no usable upstream, tooling):", sum(dropped.values()))
    for k, n in dropped.most_common():
        print("  %-18s %5d" % (k, n))
    kept = sum(len(g["rows"]) for g in groups.values())
    print("Rows kept (ALLOW+REVIEW with a git upstream):", kept)
    print("Distinct upstreams after de-duplication:", len(groups))
    print("  ALLOW (allowlist candidates):", len(allow))
    print("  review-queue:", len(review), dict(Counter(r for g in review for r in g["reasons"])))
    print("Pinned (allowlist.toml):", len(pinned),
          " with tag:", sum(1 for _, r, _ in pinned if "tag" in r),
          " commit only:", sum(1 for _, r, _ in pinned if "tag" not in r))
    print("Unpinned (unpinned.toml):", len(unpinned), dict(Counter(w for _, w, _ in unpinned)))
    multi = Counter(len({r["source"] for r in g["rows"]}) for g in groups.values())
    print("Upstreams by number of lists naming them:", dict(sorted(multi.items())))


if __name__ == "__main__":
    main()
