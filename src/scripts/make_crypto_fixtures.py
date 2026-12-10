"""Independent synthetic EncX vectors using Python's KDF/HMAC and OpenSSL AES.

Only synthetic passwords and plaintext are written. No user export is loaded.
"""
import ctypes
import hashlib
import hmac
import json
from pathlib import Path

lib = ctypes.CDLL(r"C:\Program Files\Fortinet\FortiClient\libcrypto-3-x64.dll")
lib.AES_set_encrypt_key.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
lib.AES_set_encrypt_key.restype = ctypes.c_int
lib.AES_encrypt.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
lib.AES_encrypt.restype = None
vectors = []
for length in (8, 31, 32, 47, 48, 128):
    password = "p" * length
    key_len = 16 if length < 32 else 24 if length < 48 else 32
    salt = bytes(range(key_len // 2))
    derived = hashlib.pbkdf2_hmac("sha1", password.encode(), salt, 1000, 2 * key_len + 2)
    key = ctypes.create_string_buffer(244)  # OpenSSL AES_KEY: 60 u32 words + rounds
    assert lib.AES_set_encrypt_key(derived[:key_len], key_len * 8, key) == 0
    for text in ("", "synthetic-psk", "a" * 37, "caf\u00e9-vpn"):
        plain = text.encode()
        ciphertext = bytearray()
        for index in range(0, len(plain), 16):
            counter = (index // 16 + 1).to_bytes(8, "little") + bytes(8)
            output = ctypes.create_string_buffer(16)
            lib.AES_encrypt(counter, output, key)
            ciphertext.extend(a ^ b for a, b in zip(plain[index:index + 16], output.raw))
        tag = hmac.new(derived[key_len:2 * key_len], ciphertext, "sha1").digest()[:10]
        vectors.append({"password": password, "plain": text,
                        "encoded": "EncX " + (salt + derived[-2:] + ciphertext + tag).hex()})
target = Path(__file__).resolve().parent.parent / "crates" / "fortifast-core" / "tests" / "fixtures" / "encx.json"
target.parent.mkdir(parents=True, exist_ok=True)
target.write_text(json.dumps(vectors, indent=2), encoding="utf-8")
print(f"Wrote {len(vectors)} synthetic vectors")
