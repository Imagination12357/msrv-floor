"""Prints the version of a crate on crates.io, or nothing if it is not there.

Usage: published-version.py NAME VERSION

Like crates.io, this ignores build metadata when it compares versions. The
printed version may therefore have another `+...` than VERSION. Every problem
except a missing crate is an error.
"""

import json
import sys
import urllib.error
import urllib.request

name, version = sys.argv[1:]
url = f"https://index.crates.io/{name[:2]}/{name[2:4]}/{name}"
try:
    with urllib.request.urlopen(url, timeout=30) as response:
        index = response.read().decode()
except urllib.error.HTTPError as error:
    if error.code != 404:
        raise
    index = ""

for line in index.splitlines():
    published = json.loads(line)["vers"]
    if published.split("+")[0] == version.split("+")[0]:
        print(published)
