"""Publish the signed GitHub release assets to DuskTerm's Gitee mirror."""

import hashlib
import json
import os
import sys
import uuid
from pathlib import PurePosixPath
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
    boundary = uuid.uuid4().hex
    content = (
        f'--{boundary}\r\nContent-Disposition: form-data; name="access_token"\r\n\r\n{token}\r\n'
        f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n'
        "Content-Type: application/octet-stream\r\n\r\n"
    ).encode() + data + f"\r\n--{boundary}--\r\n".encode()
    gitee(f"/releases/{release_id}/attach_files", token, method="POST", body=content,
          headers={"Content-Type": f"multipart/form-data; boundary={boundary}"})


def mirror_asset(release_id, token, name, data, urls):
    if name not in urls:
        upload_asset(release_id, token, name, data)
        urls.update(attachments(gitee(f"/releases/{release_id}", token)))
    if name not in urls:
        raise RuntimeError(f"Gitee did not return a download URL for {name}")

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
    for name, asset in assets.items():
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
