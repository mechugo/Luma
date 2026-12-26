"""
Lâmpada Tuya simulada (protocolos 3.3, 3.4 e 3.5) para testar o Luma sem hardware.
Usa as funções do próprio tinytuya para montar/abrir os pacotes.

    python tests/fake_bulb.py --port 16668 --version 3.5
"""
import argparse
import hmac
import json
import os
import socket
import struct
import threading
import time
from hashlib import sha256

from tinytuya.core import header as H
from tinytuya.core import command_types as CT
from tinytuya.core.crypto_helper import AESCipher
from tinytuya.core.message_helper import TuyaMessage, pack_message, unpack_message, parse_header

DEV_ID = "bf00000000000000fake00"
KEY = b"0123456789abcdef"


class Bulb:
    def __init__(self, version):
        self.version = version
        self.dps = {"20": False, "21": "white", "22": 500, "23": 300,
                    "24": "00f003e803e8", "25": "000e0d0000000000000000c80000", "26": 0}
        self.hdr = version.encode() + b"\x00" * 12

    # ------------------------------------------------------------ envio
    def send(self, conn, st, cmd, payload, header=False):
        st["seq"] += 1
        key = st["key"]
        if self.version == "3.3":
            enc = AESCipher(KEY).encrypt(payload, False) if payload else b""
            if header and enc:
                enc = self.hdr + enc
            msg = TuyaMessage(st["seq"], cmd, 0, struct.pack(">I", 0) + enc, 0, True, H.PREFIX_55AA_VALUE, False)
            data = pack_message(msg)
        elif self.version == "3.4":
            raw = (self.hdr + payload) if (header and payload) else payload
            enc = AESCipher(key).encrypt(raw, False) if raw else b""
            msg = TuyaMessage(st["seq"], cmd, 0, struct.pack(">I", 0) + enc, 0, True, H.PREFIX_55AA_VALUE, False)
            data = pack_message(msg, hmac_key=key)
        else:
            raw = (self.hdr + payload) if (header and payload) else payload
            msg = TuyaMessage(st["seq"], cmd, 0, raw, 0, True, H.PREFIX_6699_VALUE, True)
            data = pack_message(msg, hmac_key=key)
        conn.sendall(data)

    # ------------------------------------------------------------ recebe
    def decode(self, st, m):
        p = m.payload
        if self.version == "3.3":
            if p.startswith(b"3.3"):
                p = p[15:]
            return AESCipher(KEY).decrypt(p, False, decode_text=False) if p else b""
        if self.version == "3.4":
            p = AESCipher(st["key"]).decrypt(p, False, decode_text=False) if p else b""
        if p.startswith(self.version.encode()):
            p = p[15:]
        return p

    def handle(self, conn):
        st = {"seq": 100, "key": KEY, "nonce": None}
        buf = b""
        conn.settimeout(60)
        while True:
            try:
                chunk = conn.recv(4096)
            except socket.timeout:
                break
            if not chunk:
                break
            buf += chunk
            while len(buf) >= 16:
                try:
                    hd = parse_header(buf)
                except Exception:
                    buf = b""
                    break
                if len(buf) < hd.total_length:
                    break
                frame, buf = buf[:hd.total_length], buf[hd.total_length:]
                hk = st["key"] if self.version != "3.3" else None
                m = unpack_message(frame, hmac_key=hk, no_retcode=True)
                if self.version == "3.5" and not m.crc_good:
                    print("GCM inválido", flush=True)
                    return
                if self.version == "3.4" and not m.crc_good:
                    print("HMAC inválido", flush=True)
                    return
                self.on_msg(conn, st, m)

    def on_msg(self, conn, st, m):
        if m.cmd == CT.SESS_KEY_NEG_START:
            client_nonce = self.decode(st, m) if self.version == "3.4" else m.payload
            st["client"] = client_nonce
            st["nonce"] = os.urandom(16)
            resp = st["nonce"] + hmac.new(KEY, client_nonce, sha256).digest()
            self.send(conn, st, CT.SESS_KEY_NEG_RESP, resp)
            return
        if m.cmd == CT.SESS_KEY_NEG_FINISH:
            fin = self.decode(st, m) if self.version == "3.4" else m.payload
            assert fin == hmac.new(KEY, st["nonce"], sha256).digest(), "hmac final errado"
            x = bytes(a ^ b for a, b in zip(st["client"], st["nonce"]))
            if self.version == "3.4":
                st["key"] = AESCipher(KEY).encrypt(x, False, pad=False)
            else:
                st["key"] = AESCipher(KEY).encrypt(x, use_base64=False, pad=False, iv=st["client"][:12])[12:28]
            print("sessão negociada", flush=True)
            return

        body = self.decode(st, m)
        req = json.loads(body.decode()) if body else {}
        if m.cmd in (CT.DP_QUERY, CT.DP_QUERY_NEW):
            out = {"devId": DEV_ID, "dps": self.dps} if self.version == "3.3" else \
                  {"protocol": 4, "t": int(time.time()), "data": {"dps": self.dps}}
            self.send(conn, st, m.cmd, json.dumps(out).encode())
        elif m.cmd in (CT.CONTROL, CT.CONTROL_NEW):
            dps = req.get("dps") or req.get("data", {}).get("dps", {})
            self.dps.update(dps)
            print("set", dps, flush=True)
            self.send(conn, st, m.cmd, b"")  # ack vazio
            push = {"devId": DEV_ID, "dps": dps, "t": int(time.time())} if self.version == "3.3" else \
                   {"protocol": 4, "t": int(time.time()), "data": {"dps": dps}}
            self.send(conn, st, CT.STATUS, json.dumps(push).encode(), header=True)
        elif m.cmd == CT.HEART_BEAT:
            self.send(conn, st, CT.HEART_BEAT, b"")
        else:
            print("comando não tratado", m.cmd, flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=6668)
    ap.add_argument("--version", default="3.5")
    a = ap.parse_args()
    bulb = Bulb(a.version)
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", a.port))
    srv.listen(4)
    print("lâmpada falsa v%s em :%d" % (a.version, a.port), flush=True)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=bulb.handle, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()
