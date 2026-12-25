// 仅在重新生成 scene.ptx 时需要 Clang 的 NVPTX 后端。运行时由显卡驱动加载 PTX。
// 不依赖 CUDA 头文件或设备数学库。与 cuda.luna 的 Frame 字段按 8 字节对齐。
#define DEVICE __attribute__((device)) inline
#define ENTRY extern "C" __attribute__((global))
using U64 = unsigned long long;
using U32 = unsigned;
struct Vec {
    double x, y, z;
};
struct Face {
    U64 a, b, c;
    double tint;
};
struct Frame {
    Vec *vertices;
    Face *faces;
    Vec *view;
    U32 *colors;
    U64 *depth;
    U32 *pixels;
    U64 nvertices, nfaces, width, height, physicalWidth, physicalHeight, scale, background;
    double sy, cy, sx, cx, distance;
    U64 twoSided;
};
static_assert(sizeof(Frame) == 160 && sizeof(Vec) == 24 && sizeof(Face) == 32);

// 读取线程在一维启动网格中的位置。
DEVICE U32 lane() { return __nvvm_read_ptx_sreg_tid_x(); }
// 读取当前线程块编号，一个块负责一个三角面。
DEVICE U32 block() { return __nvvm_read_ptx_sreg_ctaid_x(); }
// 展平线程编号，便于遍历顶点或输出像素。
DEVICE U32 index1d() { return block() * __nvvm_read_ptx_sreg_ntid_x() + lane(); }
// 避免引入外部 libdevice 的平方根符号。
DEVICE double root(double v) {
    double r;
    asm("sqrt.rn.f64 %0, %1;" : "=d"(r) : "d"(v));
    return r;
}
// 按像素中心采样，把区间端点向上取整。
DEVICE int boundary(double x) {
    int r;
    asm("cvt.rpi.s32.f64 %0, %1;" : "=r"(r) : "d"(x - 0.5));
    return r;
}
// 向量差用于求边和法线。
DEVICE Vec sub(Vec a, Vec b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
// 返回向量点积，用于计算长度和朝向。
DEVICE double dot(Vec a, Vec b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
// 返回右手系叉积。
DEVICE Vec cross(Vec a, Vec b) {
    return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x};
}
// 丢弃背光方向的负贡献。
DEVICE double positive(double x) { return x > 0 ? x : 0; }
// 按 Luna 的 round 规则把光照结果量化为颜色通道。
DEVICE U32 channel(double c) { return c >= 255 ? 255 : U32(c + 0.5); }

// 每帧每个共享顶点只旋转一次，模型的原始顶点常驻显存。
ENTRY void transform(Frame f) {
    U32 i = index1d();
    if (i >= f.nvertices)
        return;
    Vec p = f.vertices[i];
    double x = p.x * f.cy + p.z * f.sy, z = p.z * f.cy - p.x * f.sy;
    f.view[i] = {x, p.y * f.cx - z * f.sx, f.distance + p.y * f.sx + z * f.cx};
}

// 与 CPU 路径相同的平面着色，叠加漫反射、轮廓光和镜面高光。
DEVICE U32 shade(Vec v, double tint) {
    double d = root(dot(v, v));
    Vec n = {v.x / d, v.y / d, v.z / d};
    double key = positive(n.y * 0.64 - n.x * 0.48 - n.z * 0.60);
    double rim = positive(n.x * 0.8 + n.y * 0.2 + n.z * 0.45);
    double h = positive(n.y * 0.358 - n.x * 0.268 - n.z * 0.894);
    h = h * h * h * h;
    double shine = 125.0 * h * h * h * h * h * h, light = 0.24 + 0.76 * key;
    U32 r = channel(7.0 + light * (33.0 + 144.0 * tint) + 57.0 * rim + shine);
    U32 g = channel(9.0 + light * (226.0 - 140.0 * tint) + 111.0 * rim + shine);
    U32 b = channel(26.0 + light * 210.0 + 140.0 * rim + shine);
    return (r << 16) | (g << 8) | b;
}

// 裁剪一条边并投影输出顶点，投影后的 z 保存深度倒数。
DEVICE int clip(Vec *out, Vec a, Vec b, const Frame &f) {
    constexpr double nearZ = 0.25;
    int count = 0;
    if (a.z >= nearZ)
        out[count++] = a;
    if ((a.z >= nearZ) != (b.z >= nearZ)) {
        double t = (nearZ - a.z) / (b.z - a.z);
        out[count++] = {a.x + t * (b.x - a.x), a.y + t * (b.y - a.y), nearZ};
    }
    double focal = 1.08 * (f.width < f.height ? f.width : f.height);
    for (int j = 0; j < count; ++j) {
        Vec p = out[j];
        double q = 1.0 / p.z;
        out[j] = {0.5 * f.width + p.x * focal * q, 0.5 * f.height - p.y * focal * q, q};
    }
    return count;
}

struct Band {
    int start, stop;
    double l, r, dl, dr, q, dx, dy;
};

// 构造上下边界均裁到画布内的半开扫描带。
DEVICE int band(Band *out, Vec a, Vec b, Vec top, Vec bottom, double dx, double dy, int height) {
    int start = boundary(a.y), stop = boundary(b.y);
    if (start < 0)
        start = 0;
    if (stop > height)
        stop = height;
    if (start >= stop)
        return 0;
    double dl = (b.x - a.x) / (b.y - a.y), dr = (bottom.x - top.x) / (bottom.y - top.y);
    double y = start + 0.5;
    *out = {start,
            stop,
            a.x + (y - a.y) * dl,
            top.x + (y - top.y) * dr,
            dl,
            dr,
            top.z + (0.5 - top.x) * dx + (y - top.y) * dy,
            dx,
            dy};
    return 1;
}

// 沿中间顶点分解投影三角形，保留 CPU 版本的共边采样规则。
DEVICE int triangle(Band *out, Vec a, Vec b, Vec c, int height) {
    if (a.y > b.y) {
        Vec t = a;
        a = b;
        b = t;
    }
    if (b.y > c.y) {
        Vec t = b;
        b = c;
        c = t;
    }
    if (a.y > b.y) {
        Vec t = a;
        a = b;
        b = t;
    }
    Vec p = sub(b, a), q = sub(c, a);
    double area = p.x * q.y - q.x * p.y;
    if (area > -0.000001 && area < 0.000001)
        return 0;
    double dx = (p.z * q.y - q.z * p.y) / area, dy = (p.x * q.z - q.x * p.z) / area;
    int n = band(out, a, b, a, c, dx, dy, height);
    return n + band(out + n, b, c, a, c, dx, dy, height);
}

// 线程块内共享投影结果，最多产生四条扫描带。每个 warp 处理一行。
// 高 32 位是正深度倒数的浮点位模式，低 32 位用反转面编号稳定处理平局。
ENTRY void rasterize(Frame f) {
    __attribute__((shared)) Band bands[4];
    __attribute__((shared)) int count;
    U32 id = block(), tid = lane();
    if (tid == 0) {
        Face face = f.faces[id];
        Vec a = f.view[face.a], b = f.view[face.b], c = f.view[face.c];
        Vec n = cross(sub(b, a), sub(c, a));
        double side = dot(n, a);
        int size = 0;
        if (side < 0 || (f.twoSided && side > 0)) {
            if (side > 0)
                n = {-n.x, -n.y, -n.z};
            Vec poly[4];
            int k = clip(poly, a, b, f);
            k += clip(poly + k, b, c, f);
            k += clip(poly + k, c, a, f);
            for (int j = 2; j < k; ++j)
                size += triangle(bands + size, poly[0], poly[j - 1], poly[j], int(f.height));
            f.colors[id] = shade(n, face.tint);
        }
        count = size;
    }
    asm volatile("bar.sync 0;" ::: "memory");
    int warps = __nvvm_read_ptx_sreg_ntid_x() / 32;
    for (int i = 0; i < count; ++i) {
        Band s = bands[i];
        for (int y = s.start + int(tid / 32); y < s.stop; y += warps) {
            double t = y - s.start;
            int a = boundary(s.l + s.dl * t), b = boundary(s.r + s.dr * t);
            int l = a < b ? a : b, r = a < b ? b : a;
            if (l < 0)
                l = 0;
            if (r > int(f.width))
                r = int(f.width);
            double q = s.q + t * s.dy;
            for (int x = l + int(tid % 32); x < r; x += 32) {
                float z = float(q + x * s.dx);
                if (z > 0) {
                    U64 key = (U64(__builtin_bit_cast(U32, z)) << 32) | (~id);
                    U64 *ptr = f.depth + y * f.width + x;
                    asm volatile("red.global.max.u64 [%0], %1;" ::"l"(ptr), "l"(key) : "memory");
                }
            }
        }
    }
}

// 将深度赢家转换为 BGRA 颜色。按窗口 DPI 还原逻辑像素覆盖，适配非整数缩放。
ENTRY void resolve(Frame f) {
    U32 i = index1d();
    if (i >= f.physicalWidth * f.physicalHeight)
        return;
    U32 w = U32(f.physicalWidth), scale = U32(f.scale);
    U32 x = ((i % w + 1) * 100 - 1) / scale, y = ((i / w + 1) * 100 - 1) / scale;
    U64 hit = x < f.width && y < f.height ? f.depth[y * f.width + x] : 0;
    f.pixels[i] = hit ? f.colors[~U32(hit)] : U32(f.background);
}
