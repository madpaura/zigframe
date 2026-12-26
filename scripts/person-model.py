#!/usr/bin/env python3
"""Turns MediaPipe's selfie_segmenter_landscape.tflite (Apache 2.0) into assets/person.bin.

Needs `pip install tflite numpy`. Not part of a normal build: the result is in the repository.
https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter_landscape/float16/latest/selfie_segmenter_landscape.tflite

The file is: "ZPM1", number of steps, number of slots, then ten u32 for each step
(kind, input a, input b, output, weights, bias, kernel h, kernel w, stride, output channels)
and then all weights as half floats. Slot 0 is the picture.
"""
import struct
import sys

import numpy as np
import tflite

raw = open(sys.argv[1], "rb").read()
model = tflite.Model.GetRootAsModel(raw, 0)
graph = model.Subgraphs(0)
names = {v: k for k, v in vars(tflite.BuiltinOperator).items() if isinstance(v, int)}
KIND = {"CONV_2D": 0, "DEPTHWISE_CONV_2D": 1, "RELU": 2, "HARD_SWISH": 3, "LOGISTIC": 4,
        "AVERAGE_POOL_2D": 5, "MEAN": 5, "MUL": 6, "ADD": 7, "RESIZE_BILINEAR": 8, "CUSTOM": 9}

weights, count, slots, steps = [], 0, {}, []
half = {}  # tensors that are only weights, already as half floats


def slot(i):
    return slots.setdefault(int(i), len(slots))


def store(i):
    global count
    at = count
    weights.append(half[int(i)])
    count += half[int(i)].size
    return at


slot(graph.Inputs(0))
for i in range(graph.OperatorsLength()):
    op = graph.Operators(i)
    code = model.OperatorCodes(op.OpcodeIndex())
    name = names[max(code.BuiltinCode(), code.DeprecatedBuiltinCode())]
    ins, out = op.InputsAsNumpy(), op.Outputs(0)
    if name == "DEQUANTIZE":
        t = graph.Tensors(int(ins[0]))
        half[int(out)] = np.frombuffer(model.Buffers(t.Buffer()).DataAsNumpy().tobytes(), "<f2")
        continue
    s = [KIND[name], slot(ins[0]), 0, 0, 0, 0, 0, 0, 1, 0]
    if name in ("CONV_2D", "DEPTHWISE_CONV_2D", "CUSTOM"):
        w = graph.Tensors(int(ins[1]))
        s[4], s[5], s[6], s[7] = store(ins[1]), store(ins[2]), w.Shape(1), w.Shape(2)
        s[9] = w.Shape(3) if name == "DEPTHWISE_CONV_2D" else w.Shape(0)
        if name == "CUSTOM":
            s[8] = 2
        else:
            o = (tflite.Conv2DOptions if name == "CONV_2D" else tflite.DepthwiseConv2DOptions)()
            o.Init(op.BuiltinOptions().Bytes, op.BuiltinOptions().Pos)
            assert o.StrideW() == o.StrideH() and o.FusedActivationFunction() == 0
            # Either the size stays, or nothing is lost at the edges.
            assert o.Padding() == 0 or w.Shape(1) == 1
            s[8] = o.StrideW()
    elif name in ("MUL", "ADD"):
        s[2] = slot(ins[1])
    s[3] = slot(out)
    steps.append(s)

with open(sys.argv[2], "wb") as f:
    f.write(b"ZPM1" + struct.pack("<II", len(steps), len(slots)))
    for s in steps:
        f.write(struct.pack("<10I", *s))
    f.write(np.concatenate(weights).tobytes())
print(len(steps), "steps,", count, "weights")
