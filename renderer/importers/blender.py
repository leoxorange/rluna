"""在 Blender 自带的 Python 中提取求值后的网格，交给 Luna 的普通 OBJ 管线。"""
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

folder = Path(sys.argv[sys.argv.index("--") + 1])
scene = bpy.context.scene
camera = scene.camera
images = {}
materials = {}


# 有相机时保持 Z 向上并转换手性，否则导出适合自动构图的 Y 向上网格。
def axes(v):
    return (v.x, -v.y, v.z) if camera else (v.x, v.z, v.y)


# 用紧凑的十进制表示向量，避免受系统区域设置影响。
def vec(values):
    return " ".join(f"{x:.9g}" for x in values)


# 沿输入端口识别直接连接的图像或法线贴图节点，打包图片同样导出为 PNG。
def image_of(socket):
    if not socket or not socket.is_linked:
        return None
    node = socket.links[0].from_node
    if node.type == "NORMAL_MAP":
        return image_of(node.inputs.get("Color"))
    if node.type != "TEX_IMAGE" or not node.image:
        return None
    image = node.image
    if image not in images:
        filename = f"texture_{len(images)}.png"
        try:
            image.file_format = "PNG"
            image.save(filepath=str(folder / filename), save_copy=True)
            images[image] = filename
        except RuntimeError as exc:
            print("Texture unavailable", image.name, exc)
            images[image] = None
    return images[image]


# 读取当前材质输出的 Principled BSDF，复杂节点网络使用可用的默认值。
def write_material(out, mat, name):
    out.write(f"newmtl {name}\n")
    if not mat:
        out.write("Kd 0.6 0.6 0.6\n")
        return
    nodes = mat.node_tree.nodes if mat.node_tree else []
    output = next((n for n in nodes if n.type == "OUTPUT_MATERIAL" and n.is_active_output), None)
    links = output.inputs["Surface"].links if output else []
    shader = links[0].from_node if links else None
    ports = shader.inputs if shader and shader.type == "BSDF_PRINCIPLED" else {}

    # 缺少端口时兼容旧版材质或仅使用视口颜色的材质。
    def get(key, fallback):
        return ports[key].default_value if key in ports else fallback

    for key, tag, default in (("Base Color", "Kd", mat.diffuse_color),
                              ("Emission Color", "Ke", (0, 0, 0))):
        image = image_of(ports.get(key))
        factor = get("Emission Strength", 1) if tag == "Ke" else 1
        color = (1, 1, 1) if image else get(key, default)[:3]
        out.write(f"{tag} {vec(x * factor for x in color)}\n")
        if image:
            out.write(f"map_{tag} {image}\n")
    for key, tag, default, mapping in (
        ("Metallic", "Pm", mat.metallic, "map_Pm"),
        ("Roughness", "Pr", mat.roughness, "map_Pr"),
        ("Alpha", "#luna_alpha", 1, "map_d"),
        ("IOR", "Ni", 1.5, None),
        ("Coat Weight", "Pc", 0, None),
        ("Coat Roughness", "Pcr", .1, None),
        ("Sheen Weight", "Ps", 0, None),
        ("Anisotropic", "aniso", 0, None),
        ("Transmission Weight", "#luna_transmission", 0, None),
    ):
        image = mapping and image_of(ports.get(key))
        if key == "Alpha" and image and ports[key].links[0].from_socket.name == "Alpha":
            # 基色图的 alpha 已随 BGRA 像素送入内核，不能再把红通道当遮罩。
            if image == image_of(ports.get("Base Color")):
                image = None
        if image:
            out.write(f"{mapping} {image}\n")
        out.write(f"{tag} {1 if image else get(key, default)}\n")
    spec = .24 * get("Specular IOR Level", .5)
    out.write(f"Ks {spec} {spec} {spec}\n")
    normal = image_of(ports.get("Normal"))
    if normal:
        out.write(f"norm {normal}\n")
        node = ports["Normal"].links[0].from_node
        if "Strength" in node.inputs:
            out.write(f"#luna_normal {node.inputs['Strength'].default_value}\n")
    radius = get("Subsurface Radius", (1, .2, .1))
    scale = get("Subsurface Scale", .05)
    out.write(f"#luna_sss {get('Subsurface Weight', 0)} {vec(x * scale for x in radius)}\n")


# 逐实例应用世界变换和逆转置法线矩阵，保留拆分法线与 UV 接缝。
def write_mesh(out, obj, mesh, matrix, vertex, corner):
    mesh.calc_loop_triangles()
    norm = matrix.to_3x3().inverted_safe().transposed()
    uv = mesh.uv_layers.active
    for v in mesh.vertices:
        out.write("v " + vec(axes(matrix @ v.co)) + "\n")
    for i, loop in enumerate(mesh.loops):
        coord = uv.data[i].uv if uv else (0, 0)
        out.write("vt " + vec(coord) + "\n")
        normal = (norm @ mesh.corner_normals[i].vector).normalized()
        out.write("vn " + vec(axes(normal)) + "\n")
    last = ""
    for tri in mesh.loop_triangles:
        slots = obj.material_slots
        mat = slots[tri.material_index].material if tri.material_index < len(slots) else None
        mat = mat.original if mat else None
        name = materials.setdefault(mat, f"surface_{len(materials)}")
        if name != last:
            out.write("usemtl " + name + "\n")
            last = name
        out.write("f " + " ".join(f"{vertex+v}/{corner+i}/{corner+i}"
                                  for v, i in zip(tri.vertices, tri.loops)) + "\n")
    return vertex + len(mesh.vertices), corner + len(mesh.loops)


# 将透视相机、背景和灯光转换到 Luna 方形画幅，面光和聚光灯近似为有半径的点光源。
def write_scene(out, graph):
    cam = camera.evaluated_get(graph)
    matrix = cam.matrix_world
    eye = matrix.translation
    rot = matrix.to_quaternion()
    target = eye + rot @ Vector((0, 0, -1))
    up = rot @ Vector((0, 1, 0))
    focal = .5 / math.tan(cam.data.angle / 2)
    out.write(f"camera {vec(axes(eye))} {vec(axes(target))} {vec(axes(up))} "
              f"{focal} {0.5-cam.data.shift_x} {0.5+cam.data.shift_y}\n")
    world = scene.world
    if world:
        nodes = world.node_tree.nodes if world.node_tree else []
        bg = next((n for n in nodes if n.type == "BACKGROUND"), None)
        color = bg.inputs["Color"].default_value[:3] if bg else world.color
        k = bg.inputs["Strength"].default_value if bg else 1
        sky = vec(x * k for x in color)
        out.write(f"sky {sky}\nground {sky}\nambient 0 0 0\n")
    for item in graph.object_instances:
        obj = item.object
        if obj.type != "LIGHT" or obj.hide_render:
            continue
        lamp = obj.data
        pos = item.matrix_world.translation
        if lamp.type == "SUN":
            direction = item.matrix_world.to_quaternion() @ Vector((0, 0, -1))
            color = vec(x * lamp.energy for x in lamp.color)
            out.write(f"sun {vec(axes(direction))} {color} {lamp.angle/2} 1\n")
        else:
            color = vec(x * lamp.energy / (4 * math.pi) for x in lamp.color)
            radius = getattr(lamp, "shadow_soft_size", getattr(lamp, "size", 0) / 2)
            out.write(f"point {vec(axes(pos))} {color} {radius}\n")


# 只操作当前后台进程的求值副本，绝不回写用户的 blend 文件。
def export():
    graph = bpy.context.evaluated_depsgraph_get()
    with (folder / "model.obj").open("w", encoding="utf8") as out:
        out.write("mtllib model.mtl\n")
        if camera:
            out.write("#luna_scene model.scene\n")
        vertex = corner = 1
        for item in graph.object_instances:
            obj = item.object
            if obj.type not in {"MESH", "CURVE", "SURFACE", "FONT"} or obj.hide_render:
                continue
            mesh = obj.to_mesh()
            try:
                vertex, corner = write_mesh(out, obj, mesh, item.matrix_world, vertex, corner)
            finally:
                obj.to_mesh_clear()
    with (folder / "model.mtl").open("w", encoding="utf8") as out:
        for mat, name in materials.items():
            write_material(out, mat, name)
    if camera:
        with (folder / "model.scene").open("w", encoding="utf8") as out:
            write_scene(out, graph)


export()
