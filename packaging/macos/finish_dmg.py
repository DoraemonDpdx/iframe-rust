"""Patch and check the Finder window settings that dmgbuild wrote.

Usage: finish_dmg.py patch|verify|alias <mount point> <volume name>

patch  -- moves the picture to .background/background.tiff, the layout that
          Finder on macOS 26 is known to load, and rebuilds the alias to it.
          dmgbuild runs Alias.for_file on whatever path the volume happens to be
          mounted at; here the alias names /Volumes/<volume>, where Finder
          mounts it for the person installing. Also drops any pBBk bookmark
          (macOS 26.2+ shows a blank window when one is present) and gives the
          window a white base colour, so labels stay dark even if the
          picture fails.
alias  -- writes the background alias record to standard output, for
          resolve_alias.swift to resolve the way Finder does.
verify -- fails unless the window uses that picture through an alias to
          .background/background.tiff on /Volumes/<volume>, with no pBBk record.
"""

import os
import sys

from ds_store import DSStore
from mac_alias import Alias

BASE = (1.0, 1.0, 1.0)
FOLDER = ".background"
NAME = "background.tiff"


def patch(d, mount, volume):
    folder = os.path.join(mount, FOLDER)
    picture = os.path.join(folder, NAME)
    os.makedirs(folder, exist_ok=True)
    old = os.path.join(mount, ".background.tiff")
    if os.path.exists(old):
        os.replace(old, picture)
    if not os.path.getsize(picture):
        sys.exit("Empty background image")
    if os.path.realpath(mount) != f"/Volumes/{volume}":
        sys.exit(f"Mount the image at /Volumes/{volume} before patching, not {mount}")
    alias = Alias.for_file(picture)
    icvp = d["."]["icvp"]
    icvp["backgroundType"] = 2
    icvp["backgroundImageAlias"] = alias.to_bytes()
    icvp["backgroundColorRed"], icvp["backgroundColorGreen"], icvp["backgroundColorBlue"] = BASE
    d["."]["icvp"] = icvp
    try:
        del d["."]["pBBk"]
    except KeyError:
        pass


def verify(d, mount, volume):
    icvp = d["."]["icvp"]
    if icvp.get("backgroundType") != 2:
        sys.exit("Finder background is not a picture")
    alias = Alias.from_bytes(icvp["backgroundImageAlias"])
    checks = {
        "file": (alias.target.filename, NAME),
        "folder": (alias.target.folder_name, FOLDER),
        "volume": (alias.volume.name, volume),
        "volume path": (alias.volume.posix_path, f"/Volumes/{volume}"),
        "path": (alias.target.posix_path, f"/{FOLDER}/{NAME}"),
    }
    for label, (found, wanted) in checks.items():
        if isinstance(found, bytes):
            found = found.decode()
        if found != wanted:
            sys.exit(f"Background alias {label} is {found!r}, expected {wanted!r}")
    try:
        d["."]["pBBk"]
    except KeyError:
        pass
    else:
        sys.exit("pBBk bookmark present; macOS 26.2+ would show a blank window")
    colour = tuple(round(icvp.get(k, 1.0), 2) for k in ("backgroundColorRed", "backgroundColorGreen", "backgroundColorBlue"))
    if colour != BASE:
        sys.exit("Crimson base colour missing")
    if not os.path.getsize(os.path.join(mount, FOLDER, NAME)):
        sys.exit("Empty background image")
    if os.path.exists(os.path.join(mount, ".background.tiff")):
        sys.exit("Stray .background.tiff left at the volume root")
    print("Finder background verified")


def dump_alias(d, mount, volume):
    sys.stdout.buffer.write(bytes(d["."]["icvp"]["backgroundImageAlias"]))


def main(mode, mount, volume):
    with DSStore.open(os.path.join(mount, ".DS_Store"), "r+" if mode == "patch" else "r") as d:
        {"patch": patch, "verify": verify, "alias": dump_alias}[mode](d, mount, volume)


if __name__ == "__main__":
    if len(sys.argv) != 4 or sys.argv[1] not in ("patch", "verify", "alias"):
        sys.exit(__doc__)
    main(*sys.argv[1:])
