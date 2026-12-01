import struct

SECTOR = 512
ATTR_DIR = 0x10
ATTR_VOLUME = 0x08
ATTR_LFN = 0x0F
BAD_CLUSTER = 0x0FFFFFF7

def _u16(buf: bytes, off: int) -> int:
    return struct.unpack_from("<H", buf, off)[0]


def _u32(buf: bytes, off: int) -> int:
    return struct.unpack_from("<I", buf, off)[0]


class Entry:
    def __init__(self, path: str, is_dir: bool, first_cluster: int, size: int) -> None:
        self.path = path
        self.is_dir = is_dir
        self.first_cluster = first_cluster
        self.size = size
        self.clusters: list[int] = []


class Volume:
    def __init__(self, image: bytes) -> None:
        if len(image) < SECTOR or image[510:512] != b"\x55\xAA":
            raise ValueError("no FAT boot sector")
        if _u16(image, 11) != SECTOR:
            raise ValueError("unsupported sector size")
        self.image = image
        self.spc = image[13]
        reserved = _u16(image, 14)
        num_fats = image[16]
        total = _u32(image, 32) or _u16(image, 19)
        if _u16(image, 22) != 0:
            raise ValueError("FAT16 volume")
        fat_sectors = _u32(image, 36)
        if self.spc == 0 or reserved == 0 or num_fats == 0 or fat_sectors == 0:
            raise ValueError("bad FAT32 geometry")
        self.cluster_bytes = SECTOR * self.spc
        self.root_cluster = _u32(image, 44) or 2
        self.fat_start = reserved * SECTOR
        self.fat_bytes = fat_sectors * SECTOR
        self.num_fats = num_fats
        self.fat_sectors = fat_sectors
        self.data_start = (reserved + num_fats * fat_sectors) * SECTOR
        self.cluster_count = (total - (reserved + num_fats * fat_sectors)) // self.spc
        self.fat = image[self.fat_start:self.fat_start + self.fat_bytes]
        self.entries: list[Entry] = []
        self.problems: list[str] = []
        self._scan()

    def entry(self, cluster: int) -> int:
        if cluster * 4 + 4 > len(self.fat):
            return BAD_CLUSTER
        return _u32(self.fat, cluster * 4) & 0x0FFFFFFF

    def chain(self, first: int) -> list[int]:
        out: list[int] = []
        seen: set[int] = set()
        cur = first
        while 2 <= cur < BAD_CLUSTER and len(out) <= self.cluster_count:
            if cur in seen:
                self.problems.append(f"loop in cluster chain at {cur}")
                break
            if cur >= 2 + self.cluster_count:
                self.problems.append(f"chain points outside volume at {cur}")
                break
            seen.add(cur)
            out.append(cur)
            cur = self.entry(cur)
        return out

    def cluster_data(self, cluster: int) -> bytes:
        off = self.data_start + (cluster - 2) * self.cluster_bytes
        return self.image[off:off + self.cluster_bytes]

    def _scan(self) -> None:
        self._scan_dir(self.root_cluster, "", 0)
        self._verify()

    def _scan_dir(self, cluster: int, path: str, depth: int) -> None:
        if depth > 16:
            self.problems.append(f"directory nesting too deep at {path or '/'}")
            return
        for dir_cluster in self.chain(cluster):
            data = self.cluster_data(dir_cluster)
            for off in range(0, len(data), 32):
                raw = data[off:off + 32]
                if len(raw) < 32 or raw[0] == 0x00:
                    return
                if raw[0] == 0xE5:
                    continue
                attr = raw[11]
                if attr == ATTR_LFN or attr & ATTR_VOLUME:
                    continue
                name = raw[0:8].decode("latin1").rstrip()
                ext = raw[8:11].decode("latin1").rstrip()
                if raw[0] == 0x05:
                    name = "\u00e5" + name[1:]
                label = name + ("." + ext if ext else "")
                if label in (".", ".."):
                    continue
                full = f"{path}/{label}" if path else label
                first = (_u16(raw, 20) << 16) | _u16(raw, 26)
                size = _u32(raw, 28)
                is_dir = bool(attr & ATTR_DIR)
                entry = Entry(full, is_dir, first, size)
                entry.clusters = self.chain(first) if first >= 2 else []
                self.entries.append(entry)
                if is_dir and first >= 2:
                    self._scan_dir(first, full, depth + 1)

    def _verify(self) -> None:
        owner: dict[int, str] = {cluster: "/" for cluster in self.chain(self.root_cluster)}
        for entry in self.entries:
            if not entry.is_dir:
                need = (entry.size + self.cluster_bytes - 1) // self.cluster_bytes
                if len(entry.clusters) < need:
                    self.problems.append(
                        f"{entry.path}: chain {len(entry.clusters)} cluster(s), needs {need} for {entry.size} bytes"
                    )
                elif len(entry.clusters) > need:
                    self.problems.append(
                        f"{entry.path}: chain {len(entry.clusters)} cluster(s), longer than {need} for {entry.size} bytes"
                    )
            for cluster in entry.clusters:
                other = owner.get(cluster)
                if other is not None:
                    self.problems.append(
                        f"cluster {cluster} shared by {other} and {entry.path}"
                    )
                else:
                    owner[cluster] = entry.path
        orphan = [
            cluster
            for cluster in range(2, 2 + self.cluster_count)
            if (self.entry(cluster) & 0x0FFFFFFF) != 0 and cluster not in owner
        ]
        if orphan:
            head = ", ".join(str(c) for c in orphan[:12])
            self.problems.append(
                f"{len(orphan)} allocated cluster(s) not referenced by any file: {head}"
            )


def check_image(image: bytes) -> list[str]:
    try:
        return Volume(image).problems
    except ValueError as exc:
        return [str(exc)]


def check_boot_log(image: bytes, name: str = "BOOT.LOG") -> list[str]:
    try:
        volume = Volume(image)
    except ValueError as exc:
        return [str(exc)]
    entry = next((entry for entry in volume.entries if entry.path == name), None)
    if entry is None:
        return [f"{name} was not written to the boot volume"]
    if entry.size == 0:
        return [f"{name} is empty"]
    return []
