"""Derive the Linux semibold face from the bundled Inter variable font."""
from ctypes import CDLL, POINTER, byref, c_char_p, c_float, c_int, c_uint, c_void_p, string_at
from pathlib import Path
from struct import pack, unpack_from

HB = CDLL("libharfbuzz.so.0")
SUBSET = CDLL("libharfbuzz-subset.so.0")


def bind(lib, name, result, *args):
    function = getattr(lib, name)
    function.restype = result
    function.argtypes = args
    return function


def tag(name):
    return int.from_bytes(name, "big")


def blob_bytes(blob):
    get_data = bind(HB, "hb_blob_get_data", c_void_p, c_void_p, POINTER(c_uint))
    length = c_uint()
    return string_at(get_data(blob, byref(length)), length.value)


def renamed_face(face):
    reference_table = bind(HB, "hb_face_reference_table", c_void_p, c_void_p, c_uint)
    table_tags = bind(HB, "hb_face_get_table_tags", c_uint, c_void_p, c_uint, POINTER(c_uint),
                      POINTER(c_uint))
    create_face = bind(HB, "hb_face_builder_create", c_void_p)
    add_table = bind(HB, "hb_face_builder_add_table", c_int, c_void_p, c_uint, c_void_p)
    create_blob = bind(HB, "hb_blob_create", c_void_p, c_char_p, c_uint, c_uint, c_void_p, c_void_p)

    name_tag = tag(b"name")
    original = blob_bytes(reference_table(face, name_tag))
    version, count, offset = unpack_from(">HHH", original)
    assert version == 0
    family = "AmpleFile Inter Semibold"
    full = "AmpleFileInter-Semibold"
    names = {1: family, 2: "Regular", 3: f"4.001;AmpleFile;{full}", 4: family, 6: full,
             16: family, 17: "Regular"}
    records = bytearray(original[:6])
    strings = bytearray()
    for i in range(count):
        platform, encoding, language, name, length, start = unpack_from(">HHHHHH", original, 6 + i * 12)
        value = original[offset + start:offset + start + length]
        if name in names:
            value = names[name].encode("utf-16be" if platform in (0, 3) else "ascii")
        records.extend(pack(">HHHHHH", platform, encoding, language, name, len(value), len(strings)))
        strings.extend(value)

    output = create_face()
    tags = (c_uint * table_tags(face, 0, None, None))()
    count = c_uint(len(tags))
    table_tags(face, 0, byref(count), tags)
    for table in tags:
        if table == name_tag:
            contents = bytes(records + strings)
            blob = create_blob(contents, len(contents), 0, None, None)
        else:
            blob = reference_table(face, table)
        assert add_table(output, table, blob)
    return output


def main():
    assets = Path(__file__).resolve().parents[4] / "crates/amplefile-desktop/assets"
    load = bind(HB, "hb_blob_create_from_file_or_fail", c_void_p, c_char_p)
    create_face = bind(HB, "hb_face_create", c_void_p, c_void_p, c_uint)
    create_input = bind(SUBSET, "hb_subset_input_create_or_fail", c_void_p)
    unicode_set = bind(SUBSET, "hb_subset_input_unicode_set", c_void_p, c_void_p)
    add_range = bind(HB, "hb_set_add_range", None, c_void_p, c_uint, c_uint)
    pin = bind(SUBSET, "hb_subset_input_pin_axis_location", c_int, c_void_p, c_void_p, c_uint, c_float)
    subset = bind(SUBSET, "hb_subset_or_fail", c_void_p, c_void_p, c_void_p)
    face_blob = bind(HB, "hb_face_reference_blob", c_void_p, c_void_p)

    source = create_face(load(bytes(assets / "InterVariable.ttf")), 0)
    config = create_input()
    add_range(unicode_set(config), 0, 0x10ffff)
    assert pin(config, source, tag(b"wght"), 600)
    face = subset(source, config)
    assert face
    (assets / "Inter-Semibold.ttf").write_bytes(blob_bytes(face_blob(renamed_face(face))))


if __name__ == "__main__":
    main()
