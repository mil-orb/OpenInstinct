"""Quick build: make the OpenInstinct firmware from Garmin's 19.10 update
with the prebuilt payloads in prebuilt/. Needs Python 3 only (no Rust, no
packages).

    python quickbuild.py                          # offers to download Garmin's zip
    python quickbuild.py Instinct_1910Beta.zip    # or use one you already have
    python quickbuild.py path/to/System_1910/GUPDATE.GCD

Writes out/GARMIN/GUPDATE.GCD (the build) and out/stock_1910/GUPDATE.GCD
(Garmin's untouched file, your way back to stock). It flashes nothing.

Every input and output is checked by SHA-256: the stock file must be Garmin's
exact 19.10, and the result must match the hash tools/build.sh recorded when it
wrote prebuilt/, so a stale or damaged payload can't reach your watch.
"""
import hashlib
import io
import os
import subprocess
import sys
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.abspath(__file__))
PRE = os.path.join(ROOT, "prebuilt")
OUT = os.path.join(ROOT, "out")
URL = ("https://download.garmin.com/gsup/006-B3126-00/19.10/full/rel/"
       "8acbe1f4-afb8-4a9b-a700-f6c8d384ba33/Instinct_1910Beta.zip")
MEMBER = "System_1910/GUPDATE.GCD"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def fail(msg):
    print("error: " + msg)
    sys.exit(1)


def manifest():
    m = {"patches": []}
    for line in open(os.path.join(PRE, "patches.txt")):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        key, _, val = line.partition(" ")
        if key in ("stock", "result", "args"):
            m[key] = val
        else:
            m["patches"].append(line)
    return m


def from_zip(data):
    z = zipfile.ZipFile(io.BytesIO(data))
    names = [i for i in z.infolist() if i.filename.endswith(MEMBER)]
    if len(names) != 1:
        fail("no %s in the zip" % MEMBER)
    if names[0].file_size > 16 << 20:
        fail("%s in the zip is too big to be the update" % MEMBER)
    return z.read(names[0])


def download():
    print("This downloads Garmin's 19.10 update (3.9 MB) from\n  " + URL)
    if input("Download it now? [y/N] ").strip().lower() not in ("y", "yes"):
        fail("nothing downloaded. Pass the zip or GUPDATE.GCD as an argument instead.")
    req = urllib.request.Request(URL, headers={"User-Agent": "OpenInstinct-quickbuild"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            data = r.read(64 << 20)
    except OSError as e:  # URLError and HTTPError are OSErrors
        fail("download failed (%s). Get the zip in a browser from the link above "
             "and pass it as an argument." % e)
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, "Instinct_1910Beta.zip")
    open(path, "wb").write(data)
    print("saved " + os.path.relpath(path, ROOT))
    return data


def main():
    m = manifest()
    if len(sys.argv) > 1:
        data = open(sys.argv[1], "rb").read()
    else:
        data = download()
    stock = from_zip(data) if data[:4] == b"PK\x03\x04" else data
    if sha(stock) != m["stock"]:
        fail("that isn't Garmin's stock 19.10 GUPDATE.GCD (sha256 %s)" % sha(stock))

    os.makedirs(os.path.join(OUT, "stock_1910"), exist_ok=True)
    os.makedirs(os.path.join(OUT, "GARMIN"), exist_ok=True)
    stock_path = os.path.join(OUT, "stock_1910", "GUPDATE.GCD")
    out_path = os.path.join(OUT, "GARMIN", "GUPDATE.GCD")
    open(stock_path, "wb").write(stock)

    patches = []
    for p in m["patches"]:
        if "@" in p:  # payload file, named relative to prebuilt/
            a, f = p.split("@", 1)
            p = a + "@" + os.path.join(PRE, f)
        patches.append(p)
    subprocess.check_call([sys.executable, "-I", os.path.join(ROOT, "tools", "patchgcd.py"),
                           stock_path, out_path] + m["args"].split() + patches,
                          stdout=subprocess.DEVNULL)

    got = sha(open(out_path, "rb").read())
    if got != m["result"]:
        os.remove(out_path)
        fail("the result doesn't match prebuilt/patches.txt (sha256 %s), deleted it" % got)
    print("""
Built out/GARMIN/GUPDATE.GCD (sha256 %s...)
Garmin's untouched file is in out/stock_1910/GUPDATE.GCD. Keep it: it puts the
watch back to stock.

To install: charge the watch above 50 %%, plug it in, copy out/GARMIN/GUPDATE.GCD
into the GARMIN folder on the watch, eject and unplug. Read docs/RECOVERY.md first.""" % got[:12])


if __name__ == "__main__":
    main()
