#!/usr/bin/env python3
"""Turns the Whisper weights published by the sherpa-onnx project into the file whisper.cpp reads.

usage: speech-model.py DIR SIZE MEL_FILTERS.npz OUT.bin

DIR holds SIZE-encoder.onnx, SIZE-decoder.onnx and SIZE-tokens.txt. Needs numpy and onnx.
"""
import base64
import re
import struct
import sys

import numpy as np
import onnx
from onnx import numpy_helper

folder, size, filters, out = sys.argv[1:]


def load(part):
    model = onnx.load(f"{folder}/{size}-{part}.onnx")
    named, rest = {}, []
    for i in model.graph.initializer:
        a = numpy_helper.to_array(i)
        if i.name.startswith(("audioEncoder.", "textDecoder.")):
            named[re.sub("^audioEncoder", "encoder", re.sub("^textDecoder", "decoder", i.name))] = a
        elif a.dtype == np.float32 and a.ndim >= 1 and i.name.startswith("onnx::"):
            rest.append((int(i.name.rsplit("_", 1)[1]), a))
    # The export renumbers these, in the order the model uses them.
    rest.sort(key=lambda r: r[0])
    return model, named, [a for _, a in rest]


enc, tensors, rest = load("encoder")
info = {p.key: p.value for p in enc.metadata_props}


def linear(rest, name, bias=True):
    if bias:
        tensors[name + ".bias"] = rest.pop(0)
    tensors[name + ".weight"] = rest.pop(0).T  # MatMul keeps weights the other way round


for n in ("conv1", "conv2"):
    tensors[f"encoder.{n}.weight"] = rest.pop(0)
    tensors[f"encoder.{n}.bias"] = rest.pop(0).reshape(-1, 1)
for b in range(int(info["n_audio_layer"])):
    p = f"encoder.blocks.{b}."
    for n in ("query", "key", "value", "out"):
        linear(rest, p + "attn." + n, n != "key")
    linear(rest, p + "mlp.0")
    linear(rest, p + "mlp.2")
for b in range(int(info["n_text_layer"])):
    linear(rest, f"decoder.blocks.{b}.cross_attn.key", False)
    linear(rest, f"decoder.blocks.{b}.cross_attn.value")
assert not rest, "encoder weights left over"

_, more, rest = load("decoder")
tensors.update(more)
for b in range(int(info["n_text_layer"])):
    p = f"decoder.blocks.{b}."
    for n in ("query", "key", "value", "out"):
        linear(rest, p + "attn." + n, n != "key")
    linear(rest, p + "cross_attn.query")
    linear(rest, p + "cross_attn.out")
    linear(rest, p + "mlp.0")
    linear(rest, p + "mlp.2")
assert all(a.shape == tensors["decoder.token_embedding.weight"].T.shape for a in rest), "decoder weights left over"

mels = int(info["n_mels"])
mel = np.load(filters)[f"mel_{mels}"].astype(np.float32)
with open(f"{folder}/{size}-tokens.txt", "rb") as f:
    tokens = [base64.b64decode(line.split()[0]) for line in f if line.strip()]

with open(out, "wb") as f:
    keys = "n_vocab n_audio_ctx n_audio_state n_audio_head n_audio_layer n_text_ctx n_text_state n_text_head n_text_layer n_mels"
    f.write(struct.pack("<12i", 0x67676D6C, *(int(info[k]) for k in keys.split()), 1))
    f.write(struct.pack("<2i", *mel.shape) + mel.tobytes())
    f.write(struct.pack("<i", len(tokens)))
    for t in tokens:
        f.write(struct.pack("<i", len(t)) + t)
    for name, a in tensors.items():
        full = a.ndim < 2 or name.endswith("positional_embedding") or name.endswith("conv1.bias") or name.endswith("conv2.bias")
        a = np.ascontiguousarray(a, dtype=np.float32 if full else np.float16)
        key = name.encode()
        f.write(struct.pack("<3i", a.ndim, len(key), 0 if full else 1))
        f.write(struct.pack(f"<{a.ndim}i", *reversed(a.shape)) + key + a.tobytes())
print(f"{len(tensors)} tensors, {len(tokens)} tokens")
