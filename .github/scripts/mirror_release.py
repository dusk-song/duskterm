"""Prepare and verify Tauri update assets around action-gitee-release uploads."""

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path, PurePosixPath
from urllib.error import HTTPError
from urllib.parse import quote, unquote, urlencode, urlparse
from urllib.request import Request, urlopen

GITEE_REPO = "lily-yushan/DuskTerm"
GITEE_API = f"https://gitee.com/api/v5/repos/{GITEE_REPO}"
MAX_ATTACHMENT_SIZE = 100_000_000
USER_AGENT = "DuskTerm-release-mirror"


def request(url, *, method="GET", headers=None, body=None, missing_ok=False):
    request_headers = {"User-Agent": USER_AGENT, **(headers or {})}
    try:
        with urlopen(Request(url, data=body, headers=request_headers, method=method), timeout=120) as response:
            return response.read()
    except HTTPError as error:
        if missing_ok and error.code == 404:
            return None
        # Request URLs can contain API credentials. Never include them in errors.
        raise RuntimeError(f"{method} {urlparse(url).hostname} returned HTTP {error.code}") from None


def gitee(path, *, method="GET", payload=None, missing_ok=False):
    token = os.environ["GITEE_TOKEN"]
    url = f"{GITEE_API}{path}?{urlencode({'access_token': token})}"
    body = json.dumps(payload).encode() if payload is not None else None
    result = request(url, method=method, body=body, headers={"Content-Type": "application/json"}, missing_ok=missing_ok)
    return json.loads(result) if result else None


def attachments(release):
    prefix = f"https://gitee.com/{GITEE_REPO.lower()}/releases/download/"
    return {asset["name"]: asset["browser_download_url"] for asset in release["assets"]
            if asset.get("browser_download_url", "").lower().startswith(prefix)}


def verify_asset(path, urls):
    if path.name not in urls:
        raise RuntimeError(f"Gitee attachment is missing: {path.name}")
    with path.open("rb") as original:
        expected = hashlib.file_digest(original, "sha256").digest()
    with urlopen(Request(urls[path.name], headers={"User-Agent": USER_AGENT}), timeout=120) as response:
        actual = hashlib.file_digest(response, "sha256").digest()
    if actual != expected:
        raise RuntimeError(f"Gitee attachment differs from the prepared file: {path.name}")
    print(f"Verified {path.name}", flush=True)


def mirror_manifest(manifest, urls, assets):
    # tauri-action v1 uses the GitHub release asset API URL (ending in an ID).
    # Also accept browser download URLs used by earlier versions of the action.
    names_by_url = {asset[url_key]: name for name, asset in assets.items()
                    for url_key in ("url", "browser_download_url")}
    platforms = {}
    for target, value in manifest["platforms"].items():
        filename = names_by_url.get(value["url"], unquote(PurePosixPath(urlparse(value["url"]).path).name))
        if filename in urls:
            platforms[target] = {**value, "url": urls[filename]}
        else:
            print(f"::warning::No Gitee package for {target}: {filename}", flush=True)
    if not any(target.startswith("windows-x86_64") for target in platforms):
        raise RuntimeError("The Gitee manifest must contain the Windows x64 updater")
    return {**manifest, "platforms": platforms}


def output(name, value):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as file:
        print(f"{name}={value}", file=file)


def prepare(directory, tag, tag_path):
    repository = os.environ["GITHUB_REPOSITORY"]
    release = json.loads(subprocess.check_output([
        "gh", "api", f"repos/{repository}/releases/tags/{quote(tag, safe='')}",
    ]))
    if release["draft"] or release["prerelease"]:
        raise RuntimeError("Only published stable GitHub releases can be mirrored")
    assets = {asset["name"]: asset for asset in release["assets"]}
    if "latest.json" not in assets:
        raise RuntimeError("GitHub release has no signed update manifest")

    # Gitee limits the size of individual attachments. Use the official GitHub CLI
    # to download the eligible packages and the original updater manifest.
    selected = []
    for name, asset in assets.items():
        if asset["size"] <= MAX_ATTACHMENT_SIZE:
            selected.append(name)
        else:
            print(f"::warning::Gitee attachment limit exceeded: {name}", flush=True)
    original = directory / "original"
    original.mkdir(parents=True)
    command = ["gh", "release", "download", tag, "--repo", repository, "--dir", str(original)]
    for name in selected:
        command.extend(["--pattern", name])
    subprocess.run(command, check=True)
    manifest = json.loads((original / "latest.json").read_bytes())
    if manifest["version"].lstrip("v") != tag.lstrip("v"):
        raise RuntimeError("GitHub release tag and update manifest version differ")
    (directory / "source.json").write_text(json.dumps(assets), encoding="utf-8")

    mirror = gitee(tag_path, missing_ok=True)
    if mirror is None:
        # Keep the new release out of stable update checks until everything is verified.
        mirror = gitee("/releases", method="POST", payload={
            "tag_name": tag,
            "target_commitish": "main",
            "name": release["name"] or tag,
            "body": f"{release['body'] or ''}\n\nGitHub Release: {release['html_url']}",
            "prerelease": True,
        })
    urls = attachments(mirror)
    upload = directory / "upload"
    upload.mkdir()
    for name in sorted(selected, key=lambda name: ("-setup.exe" not in name, name)):
        path = original / name
        asset = assets[name]
        if path.stat().st_size != asset["size"]:
            raise RuntimeError(f"Incomplete GitHub download: {name}")
        if asset.get("digest"):
            with path.open("rb") as file:
                digest = hashlib.file_digest(file, "sha256").hexdigest()
            if asset["digest"] != f"sha256:{digest}":
                raise RuntimeError(f"GitHub asset digest mismatch: {name}")
        if name != "latest.json" and name not in urls:
            os.link(path, upload / name)
    output("release_id", mirror["id"])
    output("upload_assets", str(any(upload.iterdir())).lower())


def prepare_manifest(directory, tag_path):
    urls = attachments(gitee(tag_path))
    original = directory / "original"
    verified_urls = {}
    for path in original.iterdir():
        if path.name != "latest.json":
            verify_asset(path, urls)
            verified_urls[path.name] = urls[path.name]

    assets = json.loads((directory / "source.json").read_bytes())
    manifest = json.loads((original / "latest.json").read_bytes())
    mirrored = mirror_manifest(manifest, verified_urls, assets)
    (directory / "latest.json").write_text(json.dumps(mirrored, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    output("upload_manifest", str("latest.json" not in urls).lower())


def publish(directory, tag, tag_path):
    mirror = gitee(tag_path)
    verify_asset(directory / "latest.json", attachments(mirror))
    gitee(f"/releases/{mirror['id']}", method="PATCH", payload={
        "tag_name": tag,
        "name": mirror["name"],
        "body": mirror["body"],
        "prerelease": False,
    })
    print(f"Gitee release {tag} is ready", flush=True)


def main():
    tag = os.environ["RELEASE_TAG"]
    tag_path = f"/releases/tags/{quote(tag, safe='')}"
    directory = Path(os.environ["RUNNER_TEMP"]) / "duskterm-release"
    if not os.environ.get("GITEE_TOKEN"):
        raise RuntimeError("Configure the GITEE_TOKEN repository secret")
    phase = sys.argv[1]
    if phase == "prepare":
        prepare(directory, tag, tag_path)
    elif phase == "manifest":
        prepare_manifest(directory, tag_path)
    elif phase == "publish":
        publish(directory, tag, tag_path)
    else:
        raise ValueError(f"Unknown mirror phase: {phase}")


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, KeyError, ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f"::error::{error}", file=sys.stderr)
        sys.exit(1)
