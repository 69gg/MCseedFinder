#!/usr/bin/env python3
r"""Extract village Jigsaw metadata offline. Only run this on trusted official JARs.

To regenerate the checked-in tables with a JDK (17 or newer):
  python3 tools/extract_jigsaw.py --sources /path/to/sources --output native/generated \
      --version 26.4.1 26.4 26.3 26.2 1.21.11 1.21.4 1.21.1 1.20.6 1.20.1 1.19.4 1.18.2 1.16.5

Each VERSION/.artifacts directory supplies client.jar. For 1.18.2 and 1.16.5
the extractor also executes server.jar in a temporary directory. The latter
needs server_mappings.txt. Only metadata is emitted. Builds never run this tool.
Include the generated files in descending version order. Older releases can
reference arrays defined by newer ones. Use --jar for a standalone include.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import re
import struct
import subprocess
import tempfile
import zipfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Final, NoReturn


NBT_END: Final[int] = 0
NBT_BYTE: Final[int] = 1
NBT_SHORT: Final[int] = 2
NBT_INT: Final[int] = 3
NBT_LONG: Final[int] = 4
NBT_FLOAT: Final[int] = 5
NBT_DOUBLE: Final[int] = 6
NBT_BYTE_ARRAY: Final[int] = 7
NBT_STRING: Final[int] = 8
NBT_LIST: Final[int] = 9
NBT_COMPOUND: Final[int] = 10
NBT_INT_ARRAY: Final[int] = 11
NBT_LONG_ARRAY: Final[int] = 12
INT16_MIN: Final[int] = -(1 << 15)
INT16_MAX: Final[int] = (1 << 15) - 1
UINT16_MAX: Final[int] = (1 << 16) - 1
UINT32_MAX: Final[int] = (1 << 32) - 1
ENGINE_MAX_CONNECTORS: Final[int] = 64
ENGINE_MAX_POOL_TEMPLATES: Final[int] = 1024

DIRECTIONS: Final[dict[str, str]] = {
    "down": "MCJIGSAW_DIR_DOWN",
    "up": "MCJIGSAW_DIR_UP",
    "north": "MCJIGSAW_DIR_NORTH",
    "south": "MCJIGSAW_DIR_SOUTH",
    "west": "MCJIGSAW_DIR_WEST",
    "east": "MCJIGSAW_DIR_EAST",
}

START_POOLS: Final[tuple[tuple[str, str], ...]] = (
    ("plains", "village/plains/town_centers"),
    ("desert", "village/desert/town_centers"),
    ("savanna", "village/savanna/town_centers"),
    ("snowy", "village/snowy/town_centers"),
    ("taiga", "village/taiga/town_centers"),
)


class ExtractionError(RuntimeError):
    """Raised when an input resource is inconsistent or unsupported."""


class NbtReader:
    """Small strict reader for the NBT types used by structure templates."""

    def __init__(self, data: bytes) -> None:
        self._data: memoryview = memoryview(data)
        self._offset: int = 0

    def _fail(self, message: str) -> NoReturn:
        raise ExtractionError(f"NBT offset {self._offset}: {message}")

    def _read(self, length: int) -> memoryview:
        if length < 0 or self._offset + length > len(self._data):
            self._fail(f"cannot read {length} bytes")
        result = self._data[self._offset : self._offset + length]
        self._offset += length
        return result

    def _unpack(self, fmt: str) -> int | float:
        size = struct.calcsize(fmt)
        return struct.unpack(fmt, self._read(size))[0]

    def _length(self) -> int:
        value = int(self._unpack(">i"))
        if value < 0:
            self._fail(f"negative array/list length {value}")
        return value

    def _string(self) -> str:
        length = int(self._unpack(">H"))
        try:
            return self._read(length).tobytes().decode("utf-8")
        except UnicodeDecodeError as error:
            self._fail(f"invalid UTF-8 string: {error}")

    def _payload(self, tag_type: int) -> Any:
        if tag_type == NBT_BYTE:
            return int(self._unpack(">b"))
        if tag_type == NBT_SHORT:
            return int(self._unpack(">h"))
        if tag_type == NBT_INT:
            return int(self._unpack(">i"))
        if tag_type == NBT_LONG:
            return int(self._unpack(">q"))
        if tag_type == NBT_FLOAT:
            return float(self._unpack(">f"))
        if tag_type == NBT_DOUBLE:
            return float(self._unpack(">d"))
        if tag_type == NBT_BYTE_ARRAY:
            return self._read(self._length()).tobytes()
        if tag_type == NBT_STRING:
            return self._string()
        if tag_type == NBT_LIST:
            child_type = int(self._unpack(">B"))
            length = self._length()
            if child_type == NBT_END and length != 0:
                self._fail("non-empty list uses TAG_End as its element type")
            return [self._payload(child_type) for _ in range(length)]
        if tag_type == NBT_COMPOUND:
            result: dict[str, Any] = {}
            while True:
                child_type = int(self._unpack(">B"))
                if child_type == NBT_END:
                    return result
                child_name = self._string()
                result[child_name] = self._payload(child_type)
        if tag_type == NBT_INT_ARRAY:
            return [int(self._unpack(">i")) for _ in range(self._length())]
        if tag_type == NBT_LONG_ARRAY:
            return [int(self._unpack(">q")) for _ in range(self._length())]
        self._fail(f"unsupported tag type {tag_type}")

    def root_compound(self) -> dict[str, Any]:
        tag_type = int(self._unpack(">B"))
        if tag_type != NBT_COMPOUND:
            self._fail(f"root tag is {tag_type}, expected compound")
        self._string()
        value = self._payload(tag_type)
        if self._offset != len(self._data):
            self._fail(f"{len(self._data) - self._offset} trailing bytes")
        if not isinstance(value, dict):
            self._fail("root payload is not a compound")
        return value


@dataclass(frozen=True)
class Connector:
    x: int
    y: int
    z: int
    front: str
    top: str
    pool: str
    name: str
    target: str
    joint: str
    placement_priority: int
    selection_priority: int


@dataclass(frozen=True)
class Element:
    name: str
    size_x: int
    size_y: int
    size_z: int
    projection: str
    kind: str
    connectors: tuple[Connector, ...]


@dataclass(frozen=True)
class PoolEntry:
    element: int
    weight: int


@dataclass(frozen=True)
class Pool:
    name: str
    fallback: str
    entries: tuple[PoolEntry, ...]


def normalize_resource(value: str) -> str:
    value = value.strip()
    return value.removeprefix("minecraft:")


def require_dict(value: Any, context: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ExtractionError(f"{context} must be an object")
    return value


def require_list(value: Any, context: str) -> list[Any]:
    if not isinstance(value, list):
        raise ExtractionError(f"{context} must be a list")
    return value


def require_str(value: Any, context: str) -> str:
    if not isinstance(value, str):
        raise ExtractionError(f"{context} must be a string")
    return value


def require_int(value: Any, context: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ExtractionError(f"{context} must be an integer")
    return value


def require_range(value: int, minimum: int, maximum: int, context: str) -> None:
    if not minimum <= value <= maximum:
        raise ExtractionError(f"{context}={value} is outside {minimum}..{maximum}")


def orientation_parts(value: str, context: str) -> tuple[str, str]:
    try:
        front, top = value.split("_", maxsplit=1)
    except ValueError as error:
        raise ExtractionError(f"{context}: invalid orientation {value!r}") from error
    if front not in DIRECTIONS or top not in DIRECTIONS:
        raise ExtractionError(f"{context}: unknown orientation {value!r}")
    return front, top


def read_template(archive: zipfile.ZipFile, location: str, projection: str) -> Element:
    for directory in ("structure", "structures"):
        path = f"data/minecraft/{directory}/{location}.nbt"
        try:
            compressed = archive.read(path)
            break
        except KeyError:
            continue
    else:
        raise ExtractionError(f"missing structure template {location}")
    try:
        raw = gzip.decompress(compressed)
    except gzip.BadGzipFile as error:
        raise ExtractionError(f"template {path} is not gzip-compressed NBT") from error
    try:
        root = NbtReader(raw).root_compound()
    except ExtractionError as error:
        raise ExtractionError(f"cannot parse {path}: {error}") from error
    size = require_list(root.get("size"), f"{path}.size")
    if len(size) != 3:
        raise ExtractionError(f"{path}.size must have three coordinates")
    size_x, size_y, size_z = (require_int(value, f"{path}.size") for value in size)

    raw_palettes = root.get("palettes")
    palettes: list[list[Any]]
    if raw_palettes is not None:
        palettes = [require_list(value, f"{path}.palettes") for value in require_list(raw_palettes, f"{path}.palettes")]
    else:
        palettes = [require_list(root.get("palette"), f"{path}.palette")]
    if not palettes:
        raise ExtractionError(f"{path} contains no palettes")

    jigsaw_states: list[dict[int, tuple[str, str]]] = []
    for palette_index, palette in enumerate(palettes):
        states: dict[int, tuple[str, str]] = {}
        for state_id, raw_state in enumerate(palette):
            context = f"{path}.palette[{palette_index}][{state_id}]"
            state = require_dict(raw_state, context)
            # 26.3 renamed both block-state fields. Reject unknown schemas
            # instead of silently producing a village without connectors.
            name = require_str(state.get("id", state.get("Name")), f"{context}.id")
            if name != "minecraft:jigsaw":
                continue
            properties = require_dict(state.get("properties", state.get("Properties")), f"{context}.properties")
            orientation = require_str(properties.get("orientation"), f"{context}.orientation")
            states[state_id] = orientation_parts(orientation, path)
        jigsaw_states.append(states)
    if any(states != jigsaw_states[0] for states in jigsaw_states[1:]):
        raise ExtractionError(f"{path} changes Jigsaw states between palettes")

    connectors: list[Connector] = []
    for block_index, raw_block in enumerate(require_list(root.get("blocks"), f"{path}.blocks")):
        block = require_dict(raw_block, f"{path}.blocks[{block_index}]")
        state_id = require_int(block.get("state"), f"{path}.blocks[{block_index}].state")
        orientation = jigsaw_states[0].get(state_id)
        if orientation is None:
            continue
        position = require_list(block.get("pos"), f"{path}.blocks[{block_index}].pos")
        if len(position) != 3:
            raise ExtractionError(f"{path}.blocks[{block_index}].pos must have three coordinates")
        x, y, z = (require_int(value, f"{path}.blocks[{block_index}].pos") for value in position)
        nbt = require_dict(block.get("nbt"), f"{path}.blocks[{block_index}].nbt")
        front, top = orientation
        default_joint = "aligned" if front in {"north", "south", "east", "west"} else "rollable"
        joint = require_str(nbt.get("joint", default_joint), f"{path}.blocks[{block_index}].joint")
        if joint not in {"aligned", "rollable"}:
            raise ExtractionError(f"{path}: unsupported joint {joint!r}")
        connectors.append(
            Connector(
                x=x,
                y=y,
                z=z,
                front=front,
                top=top,
                pool=normalize_resource(require_str(nbt.get("pool", "minecraft:empty"), f"{path}.pool")),
                name=normalize_resource(require_str(nbt.get("name", "minecraft:empty"), f"{path}.name")),
                target=normalize_resource(require_str(nbt.get("target", "minecraft:empty"), f"{path}.target")),
                joint=joint,
                placement_priority=require_int(nbt.get("placement_priority", 0), f"{path}.placement_priority"),
                selection_priority=require_int(nbt.get("selection_priority", 0), f"{path}.selection_priority"),
            )
        )
    # StructureTemplate.buildInfoList orders block entities before the RNG shuffle.
    connectors.sort(key=lambda c: (c.y, c.x, c.z))
    return Element(location, size_x, size_y, size_z, projection, "template", tuple(connectors))


def feature_element(feature: str, projection: str) -> Element:
    connector = Connector(
        x=0,
        y=0,
        z=0,
        front="down",
        top="south",
        pool="empty",
        name="bottom",
        target="empty",
        joint="rollable",
        placement_priority=0,
        selection_priority=0,
    )
    return Element(f"feature/{feature}", 1, 1, 1, projection, "feature", (connector,))


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--jar", type=Path, help="extract one standalone include from this client JAR")
    source.add_argument("--sources", type=Path, help="root containing VERSION/.artifacts directories")
    parser.add_argument("--server-jar", type=Path, help="trusted server JAR for --jar on pre-JSON releases")
    parser.add_argument("--server-mappings", type=Path, help="official 1.16.5 server mappings for --jar")
    parser.add_argument("--version", required=True, nargs="+", help="release names")
    parser.add_argument("--output", required=True, type=Path, help="include path for --jar, directory for --sources")
    args = parser.parse_args()
    if args.jar and len(args.version) != 1:
        parser.error("--jar accepts exactly one version")
    if args.sources and (args.server_jar or args.server_mappings):
        parser.error("--sources already selects the matching server artifacts")
    if args.sources:
        if len(set(args.version)) != len(args.version) or any(
            not re.fullmatch(r"\d+(?:\.\d+)+", v) for v in args.version
        ):
            parser.error("expected distinct numeric release names")
        args.version.sort(key=lambda v: tuple(map(int, v.split("."))), reverse=True)
    return args


def c_string(value: str) -> str:
    return json.dumps(value, ensure_ascii=True)


def symbol_suffix(version: str) -> str:
    result = re.sub(r"[^A-Za-z0-9]+", "_", version).strip("_")
    if not result:
        raise ExtractionError("version must contain at least one letter or digit")
    return result.upper()


def check_version(archive: zipfile.ZipFile, version: str) -> None:
    actual = json.loads(archive.read("version.json"))["id"]
    if actual != version:
        raise ExtractionError(f"{archive.filename}: expected {version}, found {actual}")


def registry_dumper(mappings: Path) -> str:
    """1.16.5's --reports omits pools. Use the game's own registry-aware JSON codec."""
    text = mappings.read_text(encoding="utf-8")

    def mapped(owner: str, member: str) -> str:
        cls = re.search(rf"^net\.minecraft\.[\w.]+\.{owner} -> (\w+):\n((?:    .+\n)*)", text, re.M)
        if cls:
            match = re.search(rf" {member}(?:\([^)]*\))? -> (\w+)$", cls[2], re.M)
            if match:
                return f"{cls[1]}.{match[1]}"
        raise ExtractionError(f"missing mapping for {owner}.{member}")

    lookup = mapped("RegistryAccess", "registryOrThrow").split(".")[1]
    return f"""
import com.mojang.serialization.JsonOps;
import java.io.PrintWriter;

class DumpPools {{
    public static void main(String[] args) throws Exception {{
        {mapped("Bootstrap", "bootStrap")}();
        var registries = {mapped("RegistryAccess", "builtin")}();
        var ops = {mapped("RegistryWriteOps", "create")}(JsonOps.INSTANCE, registries);
        var pools = registries.{lookup}({mapped("Registry", "TEMPLATE_POOL_REGISTRY")});
        try (var out = new PrintWriter("pools.jsonl")) {{
            for (var pool : pools) {{
                var result = {mapped("StructureTemplatePool", "DIRECT_CODEC")}.encodeStart(ops, pool);
                out.println(result.result().orElseThrow());
            }}
        }}
    }}
}}
"""


def server_pools(version: str, server: Path, mappings: Path | None) -> list[tuple[str, dict[str, Any]]]:
    with zipfile.ZipFile(server) as archive:
        check_version(archive, version)
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        if version == "1.16.5" and mappings:
            source = work / "DumpPools.java"
            source.write_text(registry_dumper(mappings), encoding="utf-8")
            command = ["java", "-cp", str(server.resolve()), source.name]
        elif version == "1.18.2":
            command = ["java", "-DbundlerMainClass=net.minecraft.data.Main", "-jar", str(server.resolve()), "--reports"]
        else:
            raise ExtractionError(f"cannot extract {version} registry (1.16.5 requires server mappings)")
        result = subprocess.run(command, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if result.returncode:
            raise ExtractionError(f"{version} registry dump failed:\n{result.stdout[-2000:]}")
        if version == "1.16.5":
            documents = (work / "pools.jsonl").read_text(encoding="utf-8").splitlines()
        else:
            root = work / "generated/reports/worldgen/minecraft/worldgen/template_pool/village"
            documents = [file.read_text(encoding="utf-8") for file in root.rglob("*.json")]
        pools: list[tuple[str, dict[str, Any]]] = []
        for document in documents:
            pool = require_dict(json.loads(document), "template pool")
            name = normalize_resource(require_str(pool.get("name"), "pool name"))
            if name.startswith("village/"):
                pools.append((name, pool))
        return sorted(pools, key=lambda item: item[0])


def load_data(
    jar: Path, version: str, server: Path | None = None, mappings: Path | None = None
) -> tuple[list[Element], list[Pool]]:
    elements: list[Element] = [Element("empty", 0, 0, 0, "rigid", "empty", ())]
    element_ids: dict[tuple[str, str, str], int] = {("empty", "empty", "rigid"): 0}
    raw_pools: list[tuple[str, dict[str, Any]]] = []

    with zipfile.ZipFile(jar) as archive:
        check_version(archive, version)
        prefix = "data/minecraft/worldgen/template_pool/village/"
        for member in sorted(archive.namelist()):
            if not member.startswith(prefix) or not member.endswith(".json"):
                continue
            pool_name = member.removeprefix("data/minecraft/worldgen/template_pool/").removesuffix(".json")
            try:
                document = json.loads(archive.read(member))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise ExtractionError(f"invalid template pool JSON {member}: {error}") from error
            raw_pools.append((pool_name, require_dict(document, member)))

        if not raw_pools:
            if not server:
                raise ExtractionError(f"{version} needs --server-jar to export its template pools")
            raw_pools = server_pools(version, server, mappings)

        pools: list[Pool] = []
        for pool_name, document in raw_pools:
            entries: list[PoolEntry] = []
            for entry_index, raw_entry in enumerate(require_list(document.get("elements"), f"{pool_name}.elements")):
                entry = require_dict(raw_entry, f"{pool_name}.elements[{entry_index}]")
                raw_element = require_dict(entry.get("element"), f"{pool_name}.elements[{entry_index}].element")
                element_type = normalize_resource(require_str(raw_element.get("element_type"), f"{pool_name}.element_type"))
                weight = require_int(entry.get("weight"), f"{pool_name}.elements[{entry_index}].weight")
                if weight <= 0 or weight > 65_535:
                    raise ExtractionError(f"{pool_name}: weight {weight} is outside 1..65535")
                if element_type == "empty_pool_element":
                    element_id = 0
                else:
                    projection = require_str(raw_element.get("projection"), f"{pool_name}.projection")
                    if projection not in {"rigid", "terrain_matching"}:
                        raise ExtractionError(f"{pool_name}: unsupported projection {projection!r}")
                    if element_type == "legacy_single_pool_element":
                        location = normalize_resource(require_str(raw_element.get("location"), f"{pool_name}.location"))
                        key = ("template", location, projection)
                        if key not in element_ids:
                            element_ids[key] = len(elements)
                            elements.append(read_template(archive, location, projection))
                        element_id = element_ids[key]
                    elif element_type == "feature_pool_element":
                        feature = normalize_resource(require_str(raw_element.get("feature"), f"{pool_name}.feature"))
                        key = ("feature", feature, projection)
                        if key not in element_ids:
                            element_ids[key] = len(elements)
                            elements.append(feature_element(feature, projection))
                        element_id = element_ids[key]
                    else:
                        raise ExtractionError(f"{pool_name}: unsupported element type {element_type!r}")
                entries.append(PoolEntry(element_id, weight))
            fallback = normalize_resource(require_str(document.get("fallback"), f"{pool_name}.fallback"))
            pools.append(Pool(pool_name, fallback, tuple(entries)))

    pools.append(Pool("empty", "empty", ()))
    pool_names = {pool.name for pool in pools}
    if len(pool_names) != len(pools):
        raise ExtractionError("duplicate template pool name")
    for pool in pools:
        if pool.fallback not in pool_names:
            raise ExtractionError(f"pool {pool.name} references missing fallback {pool.fallback}")
    for element in elements:
        for connector in element.connectors:
            if connector.pool not in pool_names:
                raise ExtractionError(f"template {element.name} references missing pool {connector.pool}")
    element_names = [element.name for element in elements if element.kind != "empty"]
    if len(element_names) != len(set(element_names)):
        raise ExtractionError("different village elements resolve to the same public piece name")
    for _, start_pool in START_POOLS:
        if start_pool not in pool_names:
            raise ExtractionError(f"missing start pool {start_pool}")
    validate_generated_ranges(elements, pools)
    return elements, pools


def validate_generated_ranges(elements: list[Element], pools: list[Pool]) -> None:
    """Reject data that cannot fit the checked C representation or engine scratch arrays."""
    if len(elements) > UINT16_MAX + 1:
        raise ExtractionError(f"{len(elements)} elements exceed the uint16 ID space")
    if len(pools) > UINT16_MAX + 1:
        raise ExtractionError(f"{len(pools)} pools exceed the uint16 ID space")

    connector_offset = 0
    for element in elements:
        for axis, value in (
            ("size_x", element.size_x),
            ("size_y", element.size_y),
            ("size_z", element.size_z),
        ):
            require_range(value, 0, INT16_MAX, f"{element.name}.{axis}")
        if len(element.connectors) > ENGINE_MAX_CONNECTORS:
            raise ExtractionError(
                f"{element.name} has {len(element.connectors)} connectors; "
                f"engine maximum is {ENGINE_MAX_CONNECTORS}"
            )
        require_range(connector_offset, 0, UINT32_MAX, f"{element.name}.connector_offset")
        for index, connector in enumerate(element.connectors):
            for axis, value in (("x", connector.x), ("y", connector.y), ("z", connector.z)):
                require_range(
                    value,
                    INT16_MIN,
                    INT16_MAX,
                    f"{element.name}.connectors[{index}].{axis}",
                )
        connector_offset += len(element.connectors)

    entry_offset = 0
    for pool in pools:
        require_range(len(pool.entries), 0, UINT16_MAX, f"{pool.name}.entry_count")
        require_range(entry_offset, 0, UINT32_MAX, f"{pool.name}.entry_offset")
        expanded_size = sum(entry.weight for entry in pool.entries)
        if expanded_size > ENGINE_MAX_POOL_TEMPLATES:
            raise ExtractionError(
                f"{pool.name} expands to {expanded_size} templates; "
                f"engine maximum is {ENGINE_MAX_POOL_TEMPLATES}"
            )
        require_range(expanded_size, 0, UINT16_MAX, f"{pool.name}.total_weight")
        entry_offset += len(pool.entries)


def table_rows(elements: list[Element], pools: list[Pool]) -> tuple[dict[str, list[str]], str]:
    pool_ids = {pool.name: index for index, pool in enumerate(pools)}
    connector_rows: list[str] = []
    element_rows: list[str] = []
    connector_offset = 0
    for element in elements:
        for connector in element.connectors:
            connector_rows.append(
                "    {"
                f"{connector.x}, {connector.y}, {connector.z}, "
                f"{DIRECTIONS[connector.front]}, {DIRECTIONS[connector.top]}, "
                f"MCJIGSAW_JOINT_{connector.joint.upper()}, {pool_ids[connector.pool]}, "
                f"{connector.placement_priority}, {connector.selection_priority}, "
                f"{c_string(connector.name)}, {c_string(connector.target)}"
                "},"
            )
        kind = f"MCJIGSAW_ELEMENT_{element.kind.upper()}"
        projection = f"MCJIGSAW_PROJECTION_{element.projection.upper()}"
        element_rows.append(
            "    {"
            f"{c_string(element.name)}, {element.size_x}, {element.size_y}, {element.size_z}, "
            f"{connector_offset}, {len(element.connectors)}, {kind}, {projection}"
            "},"
        )
        connector_offset += len(element.connectors)

    entry_rows: list[str] = []
    pool_rows: list[str] = []
    entry_offset = 0
    for pool in pools:
        total_weight = sum(entry.weight for entry in pool.entries)
        max_height = max(
            (elements[entry.element].size_y for entry in pool.entries if elements[entry.element].kind != "empty"),
            default=0,
        )
        entry_rows.extend(f"    {{{entry.element}, {entry.weight}}}," for entry in pool.entries)
        pool_rows.append(
            "    {"
            f"{c_string(pool.name)}, {pool_ids[pool.fallback]}, {entry_offset}, {len(pool.entries)}, "
            f"{total_weight}, {max_height}"
            "},"
        )
        entry_offset += len(pool.entries)

    tables = {
        "CONNECTORS": connector_rows,
        "ELEMENTS": element_rows,
        "POOL_ENTRIES": entry_rows,
        "POOLS": pool_rows,
    }
    start_pool_ids = ", ".join(str(pool_ids[name]) for _, name in START_POOLS)
    return tables, start_pool_ids


TABLE_TYPES: Final[dict[str, str]] = {
    "CONNECTORS": "McJigsawConnectorData",
    "ELEMENTS": "McJigsawElementData",
    "POOL_ENTRIES": "McJigsawPoolEntryData",
    "POOLS": "McJigsawPoolData",
}


def render(
    version: str, inputs: dict[str, Path], elements: list[Element], pools: list[Pool],
    shared: dict[tuple[str, tuple[str, ...]], str],
) -> str:
    """Share identical arrays, keeping each release's own name and start pool IDs."""
    suffix = symbol_suffix(version)
    lines = [
        "/* Generated by tools/extract_jigsaw.py; do not edit manually.",
        f" * Minecraft version: {version}",
    ]
    for source, path in inputs.items():
        lines.append(f" * {source} SHA-256: {hashlib.sha256(path.read_bytes()).hexdigest()}")
    lines.extend([
        " * Contains only pool weights, dimensions and Jigsaw connector metadata.",
        " */",
        "",
    ])
    tables, start_pool_ids = table_rows(elements, pools)
    fields = [f"    {c_string(version)},"]
    for kind, rows in tables.items():
        key = (kind, tuple(rows))
        if key not in shared:
            shared[key] = f"MCJIGSAW_{kind}_{suffix}"
            lines.extend([f"static const {TABLE_TYPES[kind]} {shared[key]}[] = {{", *rows, "};", ""])
        symbol = shared[key]
        fields.extend([f"    {symbol},", f"    sizeof({symbol}) / sizeof({symbol}[0]),"])
    lines.extend([
        f"const McJigsawData MCJIGSAW_VILLAGE_DATA_{suffix} = {{",
        *fields,
        f"    {{{start_pool_ids}}},",
        "};",
        "",
    ])
    return "\n".join(lines)


def main() -> int:
    args = parse_args()
    shared: dict[tuple[str, tuple[str, ...]], str] = {}
    outputs: dict[Path, str] = {}
    for version in args.version:
        jar: Path = args.jar if args.jar else args.sources / version / ".artifacts/client.jar"
        server: Path | None = args.server_jar
        mappings: Path | None = args.server_mappings
        inputs = {"Source JAR": jar}
        if version in {"1.16.5", "1.18.2"}:
            if args.sources:
                server = jar.with_name("server.jar")
                if version == "1.16.5":
                    mappings = jar.with_name("server_mappings.txt")
            if server:
                inputs["Server JAR"] = server
            if mappings:
                inputs["Server mappings"] = mappings
        elements, pools = load_data(jar, version, server, mappings)
        output: Path = args.output
        if args.sources:
            output /= f"village_{symbol_suffix(version)}.inc"
        outputs[output] = render(version, inputs, elements, pools, shared)
        print(
            f"{version}: {len(elements)} elements, "
            f"{sum(len(e.connectors) for e in elements)} connectors, "
            f"{len(pools)} pools, {sum(len(p.entries) for p in pools)} entries"
        )
    for output, generated in outputs.items():
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_text(generated, encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
