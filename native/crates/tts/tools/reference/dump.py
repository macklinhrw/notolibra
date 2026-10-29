"""Prints an ONNX graph one node per line, with inferred shapes and small
constants inline: python dump.py <model.onnx>"""
import onnx, sys
from onnx import shape_inference, numpy_helper
m = onnx.load(sys.argv[1])
try:
    m = shape_inference.infer_shapes(m)
except Exception as e:
    print("# shape inference failed", e)
g = m.graph
shapes = {}
for v in list(g.value_info) + list(g.input) + list(g.output):
    t = v.type.tensor_type
    shapes[v.name] = [d.dim_value if d.dim_value else (d.dim_param or "?") for d in t.shape.dim]
inits = {i.name: i for i in g.initializer}
def nm(x):
    if x in inits:
        a = numpy_helper.to_array(inits[x])
        if a.size <= 4:
            return f"#{a.flatten().tolist()}"
        return f"W[{x}:{list(a.shape)}]"
    s = shapes.get(x)
    return f"{x}{s if s is not None else ''}"
for i, n in enumerate(g.node):
    attrs = []
    for a in n.attribute:
        v = onnx.helper.get_attribute_value(a)
        if isinstance(v, bytes): v = v.decode()
        if isinstance(v, onnx.TensorProto):
            arr = numpy_helper.to_array(v); v = arr.flatten().tolist() if arr.size <= 8 else f"tensor{list(arr.shape)}"
        attrs.append(f"{a.name}={v}")
    print(f"{i:4d} {n.op_type:<18} {', '.join(nm(x) for x in n.input)} -> {', '.join(nm(x) for x in n.output)}  {' '.join(attrs)}  [{n.name}]")
