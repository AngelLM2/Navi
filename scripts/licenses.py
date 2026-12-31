"""The notices of all that goes inside navi.exe: `python scripts/licenses.py` writes them again.

With `--check` it only says whether some library came in or changed since: the lint runs it.
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILE = ROOT / "crates" / "navi-app" / "licenses.txt"
NOTICE = re.compile(r"^(third-party|licen[cs]e|copying|copyright|notice|unlicense|ofl)", re.I)
RULE = "=" * 78


def libraries():
    """What is linked into the program for Windows, and not what only builds or tests it."""
    asked = ["cargo", "metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"]
    said = subprocess.run(asked, cwd=ROOT, capture_output=True, encoding="utf-8", check=True).stdout
    said = json.loads(said)
    packages = {package["id"]: package for package in said["packages"]}
    nodes = {node["id"]: node for node in said["resolve"]["nodes"]}
    seen, to_see = set(), [id for id, package in packages.items() if package["name"] == "navi-app"]
    while to_see:
        id = to_see.pop()
        if id not in seen:
            seen.add(id)
            to_see += [d["pkg"] for d in nodes[id]["deps"] if any(kind["kind"] is None for kind in d["dep_kinds"])]
    found = [packages[id] for id in seen if packages[id]["source"]]
    return sorted(found, key=lambda package: (package["name"], package["version"]))


def line(package):
    where = f" <{package['repository']}>" if package.get("repository") else ""
    return f"{package['name']} {package['version']}: {package.get('license') or 'no texto abaixo'}{where}"


def in_the_package(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    # What is written in C++ inside another library has a notice of its own, deeper.
    deep = package["name"].startswith("transcribe-cpp")
    files = [file for file in (folder.rglob("*") if deep else folder.iterdir()) if file.is_file() and NOTICE.match(file.name)]
    files += [file for name in ("LICENSES", "licenses") if (folder / name).is_dir() for file in (folder / name).iterdir()]
    if "Slint" in (package.get("license") or ""):
        files = [file for file in files if "Royalty" in file.name]
    return [file.read_text(encoding="utf-8", errors="replace") for file in sorted(set(files)) if file.is_file()]


def in_the_repository(package):
    """Some leave it out of the package. Needs `gh`."""
    place = re.match(r"https://github\.com/([^/]+/[^/#]+?)(?:\.git)?(?:/|$)", package.get("repository") or "")
    if not place:
        return []

    def ask(*words):
        return subprocess.run(["gh", "api", *words], capture_output=True, encoding="utf-8").stdout

    contents = f"repos/{place[1]}/contents"
    names = ask(contents, "--jq", '.[]|select(.type=="file")|.name').splitlines()
    raw = ("-H", "Accept: application/vnd.github.raw")
    return [ask(*raw, f"{contents}/{name}") for name in names if NOTICE.match(name)]


def write():
    texts, without = {}, []
    packages = libraries()
    for package in packages:
        found = [text.strip().replace("\r\n", "\n") for text in in_the_package(package) or in_the_repository(package)]
        if not any(found):
            without.append(package["name"])
        for text in filter(None, found):
            same = hashlib.sha1(re.sub(r"\s+", " ", text).encode()).hexdigest()
            texts.setdefault(same, (text, set()))[1].add(f"{package['name']} {package['version']}")
    if without:
        sys.exit(f"no notice found for: {', '.join(without)}")
    said = [
        "LICENÇAS",
        "",
        "O Navi é MIT, (c) 2026 Angel (AngelLM2): https://github.com/AngelLM2/Navi",
        "",
        "Ele leva dentro as bibliotecas e as fontes abaixo, feitas por outras pessoas. Cada uma segue a licença dela.",
        "Os modelos de voz são o Cohere Transcribe 2 (Apache 2.0) e só são baixados quando você pede.",
        "",
        "== Bibliotecas ==",
        "",
        *map(line, packages),
    ]
    for text, whose in sorted(texts.values(), key=lambda each: min(each[1])):
        said += ["", RULE, f"De: {', '.join(sorted(whose))}", RULE, "", text]
    for font in sorted((ROOT / "crates/navi-app/ui/fonts").glob("*.txt")):
        said += ["", RULE, f"Fonte: {font.stem}", RULE, "", font.read_text(encoding="utf-8").strip()]
    FILE.write_text("\n".join(said) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(packages)} libraries, {len(texts)} notices, {FILE.stat().st_size // 1024} KB")


def check():
    written = FILE.read_text(encoding="utf-8").split("== Bibliotecas ==\n\n", 1)[1].split(f"\n\n{RULE}", 1)[0]
    written, now = set(written.splitlines()), set(map(line, libraries()))
    if written != now:
        for name in sorted(now ^ written):
            print("+" if name in now else "-", name)
        sys.exit("licenses.txt is of other libraries: run `python scripts/licenses.py`")
    print(f"ok: {len(now)} libraries")


check() if "--check" in sys.argv else write()
