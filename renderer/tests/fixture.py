"""为后台导入测试创建带打包纹理、修改器和默认相机的 blend 文件。"""
import sys
from pathlib import Path

import bpy

cube = bpy.context.active_object
mat = cube.active_material or bpy.data.materials.new("Coated")
if not mat.node_tree:
    mat.use_nodes = True
nodes = mat.node_tree.nodes
bsdf = nodes.get("Principled BSDF")
tex = nodes.new("ShaderNodeTexImage")
img = bpy.data.images.new("tiles", width=64, height=64)
img.pixels = [channel for y in range(64) for x in range(64)
              for channel in ((.8, .1, .06, 1) if (x // 16 + y // 16) % 2 else (.04, .7, .22, 1))]
img.pack()
tex.image = img
mat.node_tree.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
bsdf.inputs["Coat Weight"].default_value = .7
bsdf.inputs["Roughness"].default_value = .3
cube.data.materials.clear()
cube.data.materials.append(mat)
mod = cube.modifiers.new("round", "BEVEL")
mod.segments = 6
mod.width = .18
bpy.ops.wm.save_as_mainfile(filepath=str(Path(sys.argv[-1]).resolve()))
