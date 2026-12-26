// 通用离线三角网格渲染。几何、材质、相机和光源均来自 Luna 上传的数据。
// 使用 PTX 内建指令，不依赖 CUDA Toolkit。
#define D __attribute__((device)) inline
#define K extern "C" __attribute__((global))
using U = unsigned;
using I = unsigned long long;
struct V {
    float x, y, z;
};

// 主机端以双精度传输，求交与着色使用单精度。
struct P {
    double x, y, z;
};
struct Triangle {
    P a, u, v, na, nb, nc;
    I material, offset, res;
    double area;
};
struct Node {
    P low, high;
    I skip, first, end;
};
struct Material {
    P kd, ks, ke, tf, bump;
    double gloss, ior, opacity, red, blue;
    I inside, outside;
};
struct Settings {
    P eye, forward, right, down, sky, ground, ambient, center;
    double radius, sx, sy;
    I lights;
};
struct Light {
    P vector, color;
    double radius, weight;
    I kind;
};
struct Scene {
    float *map;
    U *pixels;
    V *sum;
    Triangle *tri;
    U *preview;
    I spare, count, texels, side, samples, batch, start, photons;
    Node *nodes;
    Material *mats;
    Settings *view;
    Light *lights;
    I emitters, pad[2];
};
static_assert(sizeof(Scene) == 160 && sizeof(Triangle) == 176 && sizeof(Node) == 72);
static_assert(sizeof(Material) == 176 && sizeof(Settings) == 224 && sizeof(Light) == 72);
// 返回一维工作项编号。
D U id() {
    return __nvvm_read_ptx_sreg_ctaid_x() * __nvvm_read_ptx_sreg_ntid_x() +
           __nvvm_read_ptx_sreg_tid_x();
}
// 向量相加，支持点加位移。
D V operator+(V a, V b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
// 向量相减，支持求两点间的位移。
D V operator-(V a, V b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
// 按标量缩放向量。
D V operator*(V a, float b) { return {a.x * b, a.y * b, a.z * b}; }
// 计算向量点积。
D float dot(V a, V b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
// 正平方根。
D float root(float a) {
    float r;
    asm("sqrt.rn.f32 %0,%1;" : "=f"(r) : "f"(a));
    return r;
}
// 按长度归一化方向。
D V unit(V a) { return a * (1.f / root(dot(a, a) + 1e-30f)); }
// 取绝对值。
D float ab(float x) { return x < 0 ? -x : x; }
// 向下取整供纹理查找使用。
D int down(float v) {
    int r;
    asm("cvt.rmi.s32.f32 %0,%1;" : "=r"(r) : "f"(v));
    return r;
}
// 自然指数用于吸收与柔和的光源边界。
D float ex(float v) {
    float r;
    asm("ex2.approx.f32 %0,%1;" : "=f"(r) : "f"(v * 1.442695f));
    return r;
}
// 正弦用于圆盘采样和可选的表面扰动。
D float wave(float v) {
    float r;
    asm("sin.approx.f32 %0,%1;" : "=f"(r) : "f"(v));
    return r;
}
// 归一化权重。
D float sat(float x) { return x < 0 ? 0 : x > 1 ? 1 : x; }
// 求平方。
D float sq(float a) { return a * a; }
// 提供平滑的软边缘。
D float smooth(float a) {
    a = sat(a);
    return a * a * (3 - 2 * a);
}
// 整数混合，使相邻像素和光子使用独立样本。
D U hash(U x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    return x ^ (x >> 16);
}
// 返回一个均匀随机数并推进种子。
D float rng(U &s) {
    s = hash(s + 0x9e3779b9u);
    return (s >> 8) * 0x1p-24f;
}
// 取当前波段的颜色分量，按红、绿、蓝顺序采样。
D float rgb(int c, float r, float g, float b) { return c == 0 ? r : c == 1 ? g : b; }

// 从主机记录读取坐标。
D V vec(P p) { return {float(p.x), float(p.y), float(p.z)}; }
// 按波段提取光源或材质颜色。
D float channel(P p, int c) { return rgb(c, p.x, p.y, p.z); }
// 求叉积。
D V cross(V a, V b) {
    return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x};
}
// 非负数乘方用于高光指数和透射衰减。
D float power(float x, float k) {
    if (x <= 0)
        return 0;
    float log;
    asm("lg2.approx.f32 %0,%1;" : "=f"(log) : "f"(x));
    return ex(log * k * .69314718f);
}
// 返回与给定方向垂直的稳定切向量。
D V tangent(V d) { return unit(cross(d, ab(d.z) < .95f ? V{0, 0, 1} : V{0, 1, 0})); }
// 在垂直于轴的平面内均匀采样圆盘。
D V disk(V d, float radius, U &seed) {
    V t = tangent(d);
    float a = rng(seed) * 6.2831853f, r = root(rng(seed)) * radius;
    return (t * wave(a) + cross(d, t) * wave(a + 1.5707963f)) * r;
}
// 保护平行射线，避免包围盒边界上出现 0 乘无穷大。
D float inv(float x) { return ab(x) > 1e-19f ? 1 / x : (x < 0 ? -1e19f : 1e19f); }
// 对包围盒的一对平行面收紧有效距离区间。
D void slab(float lo, float hi, float o, float r, float &a, float &b) {
    float x = (lo - o) * r, y = (hi - o) * r;
    if (x > y) {
        float t = x;
        x = y;
        y = t;
    }
    a = a > x ? a : x;
    b = b < y ? b : y;
}
struct Hit {
    float t, u, v;
    int face;
};
constexpr float eps = 0.000025f;
// 按深度优先顺序无栈遍历 BVH。叶子使用 Möller–Trumbore 求重心坐标。
D Hit intersect(const Scene &s, V p, V d, float limit = 1e20f, bool shadow = false) {
    Hit h = {limit, 0, 0, -1};
    V invD = {inv(d.x), inv(d.y), inv(d.z)};
    for (U j = 0; j < s.count;) {
        const Node &n = s.nodes[j];
        float a = eps, b = h.t;
        slab(n.low.x, n.high.x, p.x, invD.x, a, b);
        slab(n.low.y, n.high.y, p.y, invD.y, a, b);
        slab(n.low.z, n.high.z, p.z, invD.z, a, b);
        if (a > b + eps) {
            j = n.skip;
            continue;
        }
        ++j;
        for (U k = n.first; k < n.end; k++) {
            const Triangle &f = s.tri[k];
            V edge = vec(f.u), side = vec(f.v), q = cross(d, side);
            float det = dot(edge, q);
            if (ab(det) < 1.e-12f)
                continue;
            V delta = p - vec(f.a);
            float u = dot(q, delta) / det;
            if (u < 0 || u > 1)
                continue;
            V r = cross(delta, edge);
            float v = dot(r, d) / det;
            if (v < 0 || u + v > 1)
                continue;
            float t = dot(r, side) / det;
            if (t <= eps || t >= h.t)
                continue;
            h = {t, u, v, int(k)};
            if (shadow)
                return h;
        }
    }
    return h;
}
// 插值 OBJ 的独立顶点法线。材质可以选择世界空间的纵向细纹扰动。
D V normal(const Scene &s, Hit h, V p, V d) {
    const Triangle &f = s.tri[h.face];
    V n = unit(vec(f.na) * (1 - h.u - h.v) + vec(f.nb) * h.u + vec(f.nc) * h.v);
    P b = s.mats[f.material].bump;
    if (b.x > 0 && b.y > 0 && ab(n.z) < .9f) {
        float x = (p.x + .51f * p.y) * b.y + .11f * wave(p.z * b.z * 7);
        int line = down(x);
        U seed = hash(line);
        float offset = x - line - rng(seed);
        float groove = ex(-sq(offset / .1f)) * (rng(seed) - .5f);
        float strength = b.x * (wave(x * 3.1f) + 16 * groove * wave(p.z * b.z * 3 + line % 91));
        n = unit(n + unit(V{-n.y, n.x, 0}) * strength);
    }
    return dot(n, d) > 0 ? n * (-1) : n;
}
// 介质零为空气。色散由每种材质给出的红蓝折射率偏差决定。
D float index(const Scene &s, I id, int c) {
    if (!id)
        return 1;
    const Material &m = s.mats[id];
    return m.ior + rgb(c, -m.red, 0, m.blue);
}
// Tf 给出单位距离的透射率，传播距离控制吸收量。
D float transmission(const Scene &s, I medium, int c, float t) {
    return medium ? power(sat(channel(s.mats[medium].tf, c)), t) : 1;
}
// 处理显式介质界面、菲涅耳反射、折射和全反射。
D void scatter(const Scene &s, const Material &m, V n, V &d, I &medium, int c, U &seed) {
    I next = medium == m.inside ? m.outside : m.inside;
    float co = sat(-dot(d, n)), eta = index(s, medium, c) / index(s, next, c);
    float k = 1 - eta * eta * (1 - co * co);
    if (k > 0) {
        float ct = root(k);
        float F =
            .5f * (sq((eta * co - ct) / (eta * co + ct)) + sq((co - eta * ct) / (co + eta * ct)));
        if (rng(seed) > F) {
            d = unit(d * eta + n * (eta * co - ct));
            medium = next;
            return;
        }
    }
    d = unit(d + n * (2 * co));
}
// 通过光源角半径产生软阴影。
D V sunlight(const Light &lamp, U &seed) {
    V axis = vec(lamp.vector);
    return unit(axis + disk(axis, lamp.radius, seed));
}
// 原子相加可应对同一像素处的大量会聚光子。
D void add(float *p, float val) {
    asm volatile("red.global.add.f32 [%0], %1;" ::"l"(p), "f"(val) : "memory");
}
// 从方向光向透明物体集合发射光子。首次到达不透明面时按面积归一化并写入独立光子图。
K void photons(Scene s) {
    U i = id();
    if (i >= s.batch)
        return;
    U seed = hash(i + U(s.start));
    int c = (i + s.start) % 3;
    const Settings &view = *s.view;
    const Light &lamp = s.lights[hash(seed) % s.emitters];
    if (lamp.kind != 0 || lamp.weight <= 0)
        return;
    V d = sunlight(lamp, seed);
    float radius = view.radius * 1.01f;
    V p = vec(view.center) - d * (radius + eps) + disk(d, radius, seed);
    float energy = channel(lamp.color, c) * lamp.weight *
                   (3 * 3.14159265f * radius * radius * s.emitters / s.photons);
    I medium = 0;
    for (int depth = 0; depth < 16; depth++) {
        Hit hit = intersect(s, p, d);
        if (hit.face < 0)
            return;
        const Triangle &f = s.tri[hit.face];
        const Material &m = s.mats[f.material];
        energy *= transmission(s, medium, c, hit.t);
        if (m.opacity >= 1) {
            if (!depth || !f.res)
                return;
            U x = hit.u * f.res, y = hit.v * f.res;
            if (x < f.res && y < f.res)
                add(s.map + 3 * (f.offset + y * f.res + x) + c, energy / f.area);
            return;
        }
        p = p + d * hit.t;
        scatter(s, m, normal(s, hit, p, d), d, medium, c, seed);
    }
}
// 在三角形自身的重心坐标系中进行双线性过滤，避免邻面的能量串入。
D float caustic(const Scene &s, Hit hit, int c) {
    const Triangle &f = s.tri[hit.face];
    int n = f.res;
    if (!n)
        return 0;
    float x = hit.u * n - .5f, y = hit.v * n - .5f;
    int i = down(x), j = down(y);
    float result = 0, weight = 0;
    for (int b = j; b <= j + 1; b++)
        for (int a = i; a <= i + 1; a++) {
            if (a < 0 || b < 0 || a + b >= n)
                continue;
            float w = (1 - ab(x - a)) * (1 - ab(y - b));
            float edge = a + b == n - 1 ? 2 : 1;
            result += w * s.map[3 * (f.offset + b * n + a) + c] * edge;
            weight += w;
        }
    return weight > 0 ? result / weight : 0;
}
// 天地渐变和可编辑的环境柔光源用于背景与反射。
D float environment(const Scene &s, V d, int c) {
    const Settings &v = *s.view;
    float t = sat(.5f + .5f * d.z);
    float value = channel(v.sky, c) * t + channel(v.ground, c) * (1 - t);
    for (int i = 0; i < v.lights; i++) {
        const Light &l = s.lights[i];
        if (l.kind != 2)
            continue;
        value += channel(l.color, c) * ex((dot(vec(l.vector), d) - 1) / (sq(l.radius) + 1.e-7f));
    }
    return value;
}
// 计算可见光源的漫反射与 Blinn-Phong 高光。点光源阴影线段止于光源，使用平方反比衰减。
D float shade(const Scene &s, Hit hit, V p, V n, V d, int c, U &seed) {
    const Settings &v = *s.view;
    const Material &m = s.mats[s.tri[hit.face].material];
    float kd = channel(m.kd, c), ks = channel(m.ks, c);
    float value = channel(m.ke, c) + kd * (channel(v.ambient, c) + caustic(s, hit, c));
    for (int i = 0; i < v.lights; i++) {
        const Light &l = s.lights[i];
        if (l.kind == 2)
            continue;
        V wi;
        float distance = 1e20f, light = channel(l.color, c);
        if (l.kind == 0)
            wi = sunlight(l, seed) * (-1);
        else {
            V delta = vec(l.vector) - p;
            delta = delta + disk(unit(delta), l.radius, seed);
            distance = root(dot(delta, delta));
            if (distance <= eps)
                continue;
            wi = delta * (1 / distance);
            light /= sq(distance);
        }
        float diffuse = dot(n, wi);
        if (diffuse <= 0 || intersect(s, p + n * eps, wi, distance, true).face >= 0)
            continue;
        float spec = power(sat(dot(n, unit(wi - d))), m.gloss);
        value += light * (kd * diffuse + ks * spec);
    }
    return value;
}
// 相机路径可穿过任意数量的透明几何层，达到反弹预算时截断。
D float path(const Scene &s, V p, V d, int c, U &seed) {
    I medium = 0;
    float energy = 1;
    for (int bounce = 0; bounce < 20; bounce++) {
        Hit h = intersect(s, p, d);
        if (h.face < 0)
            return energy * environment(s, d, c);
        energy *= transmission(s, medium, c, h.t);
        p = p + d * h.t;
        const Material &m = s.mats[s.tri[h.face].material];
        V n = normal(s, h, p, d);
        if (m.opacity >= 1 || rng(seed) < m.opacity)
            return energy * shade(s, h, p, n, d, c, seed);
        scatter(s, m, n, d, medium, c, seed);
    }
    return 0;
}
// 在相机画幅上抖动采样，共用初始随机数降低 RGB 分离产生的彩色噪声。
K void camera(Scene s) {
    U i = id(), w = s.side;
    if (i >= w * w)
        return;
    U seed = hash(i ^ hash(s.start + 99));
    const Settings &v = *s.view;
    V eye = vec(v.eye), sum = {};
    for (int j = 0; j < s.batch; j++) {
        float x = (i % w + rng(seed)) / w - float(v.sx);
        float y = (i / w + rng(seed)) / w - float(v.sy);
        V d = unit(vec(v.forward) + vec(v.right) * x + vec(v.down) * y);
        U red = seed, green = seed;
        sum.x += path(s, eye, d, 0, red);
        sum.y += path(s, eye, d, 1, green);
        sum.z += path(s, eye, d, 2, seed);
    }
    s.sum[i] = s.sum[i] + sum;
}
// 柔和压缩高亮，应用近似伽马和少量底片颗粒。
D U encode(float x, float grain) {
    x = x < .69f ? x : 1 - .31f * ex(-3.226f * (x - .69f));
    return U(255 * sat(root(x < 0 ? 0 : x) + grain) + .5f);
}
// 完成曝光和 BGRA 打包。预览模式按窗口物理大小缩放已完成的图像。
K void finish(Scene s) {
    U i = id(), w = s.side;
    if (s.batch) {
        if (i < s.batch * s.start) {
            U a = i % s.batch, b = i / s.batch;
            U side = s.batch < s.start ? s.batch : s.start;
            U x = a - (s.batch - side) / 2, y = b - (s.start - side) / 2;
            s.preview[i] =
                (x < side && y < side) ? s.pixels[(y * w / side) * w + x * w / side] : 0xff17191bu;
        }
        return;
    }
    if (i >= w * w)
        return;
    V col = s.sum[i] * (1.f / s.samples);
    U seed = hash(i);
    float grain = (rng(seed) + rng(seed) - 1) * .019f;
    s.pixels[i] = 0xff000000 | (encode(col.x, grain) << 16) | (encode(col.y, grain) << 8) |
                  encode(col.z, grain);
}
