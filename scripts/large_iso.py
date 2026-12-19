"""Make a test fixture from CorePure64. Move the actual kernel and initrd
past 4 GiB so a truncated offset cannot boot the original payload."""
from pathlib import Path
import struct

data = bytearray(Path("target/tools/TinyCoreLinux.iso").read_bytes())
block = 2048

def extent(i):
    return struct.unpack_from("<I", data, i+2)[0]*block, struct.unpack_from("<I", data, i+10)[0]

def find(directory, name):
    i, size = extent(directory)
    end = i + size
    while i < end:
        if not data[i]:
            i = (i//block + 1)*block
            continue
        if data[i+33:i+33+data[i+32]].split(b";")[0].rstrip(b".").lower() == name:
            return i
        i += data[i]
    raise ValueError(name)

def both(i, value):
    struct.pack_into("<I", data, i, value)
    struct.pack_into(">I", data, i+4, value)

boot = find(16*block+156, b"boot")
out = Path("target/TinyCore-Large.iso")
with out.open("xb") as f:
    f.seek((1 << 32) + (128 << 20))
    for name in (b"vmlinuz64", b"corepure64.gz"):
        record = find(boot, name)
        start, size = extent(record)
        both(record+2, f.tell()//block)
        f.write(data[start:start+size])
        f.write(bytes(-size % block))
        data[start:start+size] = bytes(size)
    both(16*block+80, f.tell()//block)
    f.seek(0)
    f.write(data)
print(out, out.stat().st_size)
