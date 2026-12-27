#!/usr/bin/env python3
import argparse
import json
import os
import sys
import urllib.error
import urllib.request
from datetime import datetime, timedelta, timezone

def local_now():
    return datetime.now().astimezone()

def end_of_day(dt):
    return dt.replace(hour=23, minute=59, second=59, microsecond=999999)

def state_path(explicit=None):
    if explicit:
        return explicit
    base = os.environ.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(base, "tasmafile", "update-check.json")

def load_state(path):
    try:
        with open(path, "r", encoding="utf-8") as fh:
            data = json.load(fh)
            if isinstance(data, dict):
                return data
    except Exception:
        pass
    return {}

def save_state(path, data):
    try:
        os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
        tmp = path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as fh:
            json.dump(data, fh, ensure_ascii=False, indent=2, sort_keys=True)
            fh.write("\n")
        os.replace(tmp, path)
    except Exception:
        pass

def parse_version(text):
    text = str(text or "").strip().lstrip("vV")
    parts = []
    for chunk in text.split("."):
        digits = ""
        for ch in chunk:
            if ch.isdigit():
                digits += ch
            else:
                break
        parts.append(int(digits) if digits else 0)
    while parts and parts[-1] == 0:
        parts.pop()
    return tuple(parts)

def parse_ts(value):
    if not value:
        return None
    try:
        return datetime.fromisoformat(str(value).replace("Z", "+00:00"))
    except Exception:
        return None

def fetch_latest(repo):
    url = "https://api.github.com/repos/" + repo.strip("/") + "/releases/latest"
    req = urllib.request.Request(url, headers={"Accept": "application/vnd.github+json", "User-Agent": "tasmafile-update-check"})
    last_exc = None
    for attempt in range(2):
        try:
            with urllib.request.urlopen(req, timeout=4) as resp:
                return json.load(resp)
        except Exception as exc:
            last_exc = exc
    raise last_exc

def read_stdin():
    try:
        raw = sys.stdin.read()
        return json.loads(raw) if raw.strip() else {}
    except Exception:
        return {}

def main():
    ap = argparse.ArgumentParser(add_help=True)
    ap.add_argument("--repo", default="")
    ap.add_argument("--current-version", default="")
    ap.add_argument("--state-file", default="")
    ap.add_argument("--action", default="check", choices=["check", "snooze", "dismiss-today", "open"])
    args = ap.parse_args()

    path = state_path(args.state_file or None)
    state = load_state(path)
    now = local_now()
    snooze_until = parse_ts(state.get("snooze_until"))
    dismissed_until = parse_ts(state.get("dismissed_until"))

    if args.action == "snooze":
        until = now + timedelta(hours=24)
        state["snooze_until"] = until.astimezone(timezone.utc).isoformat()
        state.pop("dismissed_until", None)
        save_state(path, state)
        print(json.dumps({"state": "snoozed", "snooze_until": state["snooze_until"], "actions": ["check"]}, ensure_ascii=False))
        return 0

    if args.action == "dismiss-today":
        until = end_of_day(now)
        state["dismissed_until"] = until.astimezone(timezone.utc).isoformat()
        state.pop("snooze_until", None)
        save_state(path, state)
        print(json.dumps({"state": "dismissed_today", "dismissed_until": state["dismissed_until"], "actions": ["check"]}, ensure_ascii=False))
        return 0

    if args.action == "open":
        url = str(state.get("latest_url") or "")
        print(json.dumps({"state": "opened", "url": url, "actions": ["check"]}, ensure_ascii=False))
        return 0

    if snooze_until is not None and snooze_until > now.astimezone(timezone.utc):
        print(json.dumps({"state": "snoozed", "snooze_until": state.get("snooze_until"), "actions": ["open", "snooze", "dismiss-today", "check"]}, ensure_ascii=False))
        return 0
    if dismissed_until is not None and dismissed_until > now.astimezone(timezone.utc):
        print(json.dumps({"state": "dismissed_today", "dismissed_until": state.get("dismissed_until"), "actions": ["check"]}, ensure_ascii=False))
        return 0

    repo = args.repo.strip()
    current = args.current_version.strip()
    if not repo or not current:
        print(json.dumps({"state": "up_to_date", "actions": []}, ensure_ascii=False))
        return 0

    try:
        latest = fetch_latest(repo)
    except Exception as exc:
        print(json.dumps({"state": "unavailable", "error": str(exc), "actions": []}, ensure_ascii=False))
        return 0

    latest_version = str(latest.get("tag_name") or "").strip()
    url = str(latest.get("html_url") or "")
    if parse_version(latest_version) <= parse_version(current):
        state.pop("latest_version", None)
        state.pop("latest_url", None)
        save_state(path, state)
        print(json.dumps({"state": "up_to_date", "current_version": current, "latest_version": latest_version, "url": url, "actions": []}, ensure_ascii=False))
        return 0

    state["latest_version"] = latest_version
    state["latest_url"] = url
    state["checked_at"] = now.astimezone(timezone.utc).isoformat()
    save_state(path, state)
    print(json.dumps({
        "state": "update_available",
        "current_version": current,
        "latest_version": latest_version,
        "url": url,
        "actions": ["open", "snooze", "dismiss-today", "check"],
    }, ensure_ascii=False))
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
