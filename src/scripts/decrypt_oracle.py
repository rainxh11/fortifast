"""Local differential oracle. Never prints decrypted credentials."""
import ctypes
import hashlib
import json
import os
import sys
import tomllib
import xml.etree.ElementTree as ET

directory = r"C:\Program Files\Fortinet\FortiClient"
cookie = os.add_dll_directory(directory)
lib = ctypes.CDLL(os.path.join(directory, "utilsdll.dll"))
decrypt = lib.decrypt_buffer
decrypt.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p,
                    ctypes.POINTER(ctypes.c_int), ctypes.c_wchar_p]
decrypt.restype = ctypes.c_int
config = tomllib.load(open(sys.argv[2], "rb"))
tree = ET.parse(sys.argv[1])
result = {}
for name in ("preshared_key", "username"):
    value = tree.findtext(".//ipsecvpn/connections/connection//" + name)
    raw = bytes.fromhex(value.removeprefix("EncX ").strip())
    output = ctypes.create_string_buffer(4096)
    size = ctypes.c_int(len(output))
    rc = decrypt(raw, len(raw), output, ctypes.byref(size), config["config_password"])
    result[name] = {"rc": rc, "bytes": size.value if rc == 0 else None,
                    "sha256": hashlib.sha256(output.raw[:size.value]).hexdigest() if rc == 0 else None}
print(json.dumps(result))
