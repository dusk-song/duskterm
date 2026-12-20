"""Publish the signed GitHub release assets to DuskTerm's Gitee mirror."""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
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


def gitee(path, token, *, method="GET", payload=None, body=None, headers=None, missing_ok=False):
    url = f"{GITEE_API}{path}?{urlencode({'access_token': token})}"
    request_headers = dict(headers or {})
    if payload is not None:
        body = json.dumps(payload).encode()
        request_headers["Content-Type"] = "application/json"
    result = request(url, method=method, body=body, headers=request_headers, missing_ok=missing_ok)
    return json.loads(result) if result else None


def attachments(release):
    prefix = f"https://gitee.com/{GITEE_REPO.lower()}/releases/download/"
    return {asset["name"]: asset["browser_download_url"] for asset in release["assets"]
            if asset.get("browser_download_url", "").lower().startswith(prefix)}


def upload_asset(release_id, token, name, data):
    # Upload from a file so curl can handle large multipart bodies and slow links.
    # The token is sent through stdin and is not included in process arguments.
    with tempfile.TemporaryDirectory(prefix="duskterm-mirror-") as directory:
        path = Path(directory) / name
        path.write_bytes(data)
        config = (
            f"form = {json.dumps('access_token=' + token)}\n"
            f"form = {json.dumps(f'file=@{path};filename={name};type=application/octet-stream')}\n"
        )
        result = subprocess.run([
            "curl", "--silent", "--show-error", "--http1.1",
            "--connect-timeout", "30", "--max-time", "600", "--expect100-timeout", "15",
            "--speed-limit", "1024", "--speed-time", "60",
            "--config", "-", "--write-out", "\n%{http_code}",
            f"{GITEE_API}/releases/{release_id}/attach_files",
        ], input=config.encode(), capture_output=True)
        body, _, status = result.stdout.rpartition(b"\n")
        if result.returncode != 0 or status not in (b"200", b"201"):
            reason = ""
            try:
                message = json.loads(body).get("message")
                if message:
                    reason = f": {str(message).replace(token, '***')}"
            except (ValueError, AttributeError):
                pass
            raise RuntimeError(f"Upload {name} failed (curl {result.returncode}, HTTP {status.decode(errors='replace')}){reason}")


def mirror_asset(release_id, token, name, data, urls):
    if name not in urls:
        print(f"Uploading {name} ({len(data)} bytes)", flush=True)
        for attempt in range(3):
            try:
                upload_asset(release_id, token, name, data)
            except RuntimeError as error:
                print(f"::warning::{error}", flush=True)
            # An upload can succeed on the server before its response is lost.
            urls.update(attachments(gitee(f"/releases/{release_id}", token)))
            if name in urls:
                break
            if attempt < 2:
                time.sleep(5 * (attempt + 1))
    if name not in urls:
        raise RuntimeError(f"Gitee did not return a download URL for {name} after three attempts")

    # Verify that the public link works without a token and serves the original bytes.
    mirrored = request(urls[name])
    if hashlib.sha256(mirrored).digest() != hashlib.sha256(data).digest():
        raise RuntimeError(f"Gitee asset differs from the GitHub release: {name}")
    print(f"Verified {name}", flush=True)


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


def main():
    tag = os.environ["RELEASE_TAG"]
    token = os.environ.get("GITEE_TOKEN")
    if not token:
        raise RuntimeError("Configure the GITEE_TOKEN repository secret")

    github_repository = os.environ["GITHUB_REPOSITORY"]
    release = json.loads(request(
        f"https://api.github.com/repos/{github_repository}/releases/tags/{quote(tag, safe='')}",
        headers={"Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}"},
    ))
    if release["draft"] or release["prerelease"]:
        raise RuntimeError("Only published stable GitHub releases can be mirrored")
    assets = {asset["name"]: asset for asset in release["assets"]}
    if "latest.json" not in assets:
        raise RuntimeError("GitHub release has no signed update manifest")
    manifest = json.loads(request(assets["latest.json"]["browser_download_url"]))
    if manifest["version"].lstrip("v") != tag.lstrip("v"):
        raise RuntimeError("GitHub release tag and update manifest version differ")

    tag_path = f"/releases/tags/{quote(tag, safe='')}"
    mirror = gitee(tag_path, token, missing_ok=True)
    if mirror is None:
        mirror = gitee("/releases", token, method="POST", payload={
            "tag_name": tag,
            "target_commitish": "main",
            "name": release["name"] or tag,
            "body": f"{release['body'] or ''}\n\nGitHub Release: {release['html_url']}",
            "prerelease": True,
        })
    release_id = mirror["id"]
    urls = attachments(mirror)
    verified_urls = {}
    # Mirror Windows first because it is the primary distribution channel.
    ordered_assets = sorted(assets.items(), key=lambda item: ("-setup.exe" not in item[0], item[0]))
    for name, asset in ordered_assets:
        if name == "latest.json":
            continue
        if asset["size"] > MAX_ATTACHMENT_SIZE:
            print(f"::warning::Gitee attachment limit exceeded: {name}", flush=True)
            continue
        data = request(asset["browser_download_url"])
        if len(data) != asset["size"]:
            raise RuntimeError(f"Incomplete GitHub download: {name}")
        digest = asset.get("digest")
        if digest and digest != f"sha256:{hashlib.sha256(data).hexdigest()}":
            raise RuntimeError(f"GitHub asset digest mismatch: {name}")
        mirror_asset(release_id, token, name, data, urls)
        verified_urls[name] = urls[name]

    # Publish the manifest last with mirror-specific URLs and unchanged signatures.
    data = (json.dumps(mirror_manifest(manifest, verified_urls, assets), ensure_ascii=False, indent=2) + "\n").encode()
    mirror_asset(release_id, token, "latest.json", data, urls)
    gitee(f"/releases/{release_id}", token, method="PATCH", payload={
        "tag_name": tag,
        "name": mirror["name"],
        "body": mirror["body"],
        "prerelease": False,
    })
    print(f"Gitee release {tag} is ready", flush=True)


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, KeyError, ValueError, OSError) as error:
        print(f"::error::{error}", file=sys.stderr)
        sys.exit(1)
