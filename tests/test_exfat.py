import struct
from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "exfat_unit.rs"
IMAGE = ROOT / "target" / "exfat_unit.img"

SECTOR = 512
HEAP_LBA = 2
ROOT_CLUSTER = 2
BITMAP_CLUSTER = 3
UPCASE_CLUSTER = 4
FAT_LBA = 1
FAT_EOC = 0xFFFFFFFF


def u16(buf: bytes, offset: int) -> int:
    return struct.unpack_from("<H", buf, offset)[0]


def u32(buf: bytes, offset: int) -> int:
    return struct.unpack_from("<I", buf, offset)[0]


def u64(buf: bytes, offset: int) -> int:
    return struct.unpack_from("<Q", buf, offset)[0]


def cluster_lba(cluster: int) -> int:
    return HEAP_LBA + cluster - 2


def read_cluster(image: bytes, cluster: int, size: int = SECTOR) -> bytes:
    start = cluster_lba(cluster) * SECTOR
    return image[start : start + size]


def entry_checksum(entries: list[bytes]) -> int:
    total = 0
    for index, entry in enumerate(entries):
        for offset, byte in enumerate(entry):
            if index == 0 and offset in (2, 3):
                continue
            total = ((total >> 1) | ((total & 1) << 15)) & 0xFFFF
            total = (total + byte) & 0xFFFF
    return total


def upcase_unit(table: list[int], unit: int) -> int:
    if unit < len(table):
        return table[unit]
    if unit < 0x80:
        return ord(chr(unit).upper())
    return unit


def name_hash(table: list[int], units: list[int]) -> int:
    value = 0
    for unit in units:
        upcased = upcase_unit(table, unit)
        for byte in (upcased & 0xFF, upcased >> 8):
            value = ((value >> 1) | ((value & 1) << 15)) & 0xFFFF
            value = (value + byte) & 0xFFFF
    return value


def parse_set(buf: bytes, offset: int, upcase: list[int]) -> dict:
    primary = buf[offset : offset + 32]
    assert primary[0] == 0x85
    count = primary[1]
    entries = [buf[offset + i * 32 : offset + (i + 1) * 32] for i in range(count + 1)]
    assert len(entries[-1]) == 32
    assert entry_checksum(entries) == u16(primary, 2)

    stream = entries[1]
    assert stream[0] == 0xC0
    name_len = stream[3]
    name_entries = entries[2:]
    assert len(name_entries) == (name_len + 14) // 15

    units: list[int] = []
    for entry in name_entries:
        assert entry[0] == 0xC1
        for index in range(15):
            if len(units) == name_len:
                break
            units.append(u16(entry, 2 + index * 2))

    return {
        "name": "".join(chr(unit) for unit in units),
        "units": units,
        "attributes": u16(primary, 4),
        "flags": stream[1],
        "hash": u16(stream, 4),
        "valid_len": u64(stream, 8),
        "first_cluster": u32(stream, 20),
        "data_len": u64(stream, 24),
        "upcase": upcase,
    }


def test_exfat_unit_tests_and_image() -> None:
    run_rust_unit_tests(SOURCE, "exfat_tests")

    image = IMAGE.read_bytes()
    assert len(image) == 128 * SECTOR

    assert image[3:11] == b"EXFAT   "
    assert image[510] == 0x55 and image[511] == 0xAA
    assert u64(image, 72) == HEAP_LBA + 64
    assert u32(image, 80) == 1
    assert u32(image, 84) == 1
    assert u32(image, 88) == HEAP_LBA
    assert u32(image, 92) == 64
    assert u32(image, 96) == ROOT_CLUSTER
    assert image[108] == 9
    assert image[109] == 0
    assert image[110] == 1

    fat = image[FAT_LBA * SECTOR : (FAT_LBA + 1) * SECTOR]
    assert u32(fat, ROOT_CLUSTER * 4) == FAT_EOC
    assert u32(fat, 6 * 4) == FAT_EOC

    bitmap = read_cluster(image, BITMAP_CLUSTER)
    assert bitmap[0] == 0xFF
    assert bitmap[1] == 0x01

    upcase_bytes = read_cluster(image, UPCASE_CLUSTER, 256)
    upcase = [u16(upcase_bytes, offset) for offset in range(0, 256, 2)]

    root = read_cluster(image, ROOT_CLUSTER)
    assert root[0] == 0x81
    assert u32(root, 20) == BITMAP_CLUSTER
    assert u64(root, 24) == 8
    assert root[32] == 0x82
    assert u32(root, 52) == UPCASE_CLUSTER
    assert u64(root, 56) == 256

    hello = parse_set(root, 2 * 32, upcase)
    assert hello["name"] == "hello.txt"
    assert hello["attributes"] & 0x10 == 0
    assert hello["flags"] & 0x03 == 0x03
    assert hello["hash"] == name_hash(upcase, hello["units"])
    assert hello["valid_len"] == 11
    assert hello["first_cluster"] == 5
    assert hello["data_len"] == 11
    assert read_cluster(image, 5)[:11] == b"hello exfat"

    sub = parse_set(root, 5 * 32, upcase)
    assert sub["name"] == "sub"
    assert sub["attributes"] & 0x10 == 0x10
    assert sub["flags"] & 0x03 == 0x01
    assert sub["hash"] == name_hash(upcase, sub["units"])
    assert sub["valid_len"] == SECTOR
    assert sub["first_cluster"] == 6
    assert sub["data_len"] == SECTOR

    sub_dir = read_cluster(image, 6)
    inner = parse_set(sub_dir, 0, upcase)
    assert inner["name"] == "inner.bin"
    assert inner["flags"] & 0x03 == 0x03
    assert inner["hash"] == name_hash(upcase, inner["units"])
    assert inner["valid_len"] == 5
    assert inner["first_cluster"] == 7
    assert inner["data_len"] == 5
    assert read_cluster(image, 7)[:5] == b"inner"

    stream = parse_set(root, 8 * 32, upcase)
    assert stream["name"] == "stream.bin"
    assert stream["attributes"] & 0x10 == 0
    assert stream["flags"] & 0x03 == 0x03
    assert stream["hash"] == name_hash(upcase, stream["units"])
    assert stream["valid_len"] == 1500
    assert stream["first_cluster"] == 8
    assert stream["data_len"] == 1500
    assert u32(fat, 8 * 4) == 0
    expected = bytes(value % 251 for value in range(1500))
    written = b"".join(read_cluster(image, cluster) for cluster in (8, 9, 10))
    assert written[:1500] == expected
