// 通用离线三角网格渲染。几何、材质、相机和光源均来自 Luna 上传的数据。
// 使用 PTX 内建指令，不依赖 CUDA Toolkit。
#ifdef LUNA_CPU
#define D inline
#define K static
#define FRAME const Scene &
#define THREAD , U tid
#else
#define THREAD
#define D __attribute__((device)) inline
#define FRAME Scene
#define K extern "C" __attribute__((global))
#endif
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
    double uv[6];
};
struct Node {
    P low, high;
    I skip, first, end;
};
struct Texture {
    const U *data;
    U w, h;
};
struct Material {
    P kd, ks, ke, tf, bump;
    double gloss, ior, opacity, red, blue;
    I inside, outside;
    double rough, metal, coat, coatRough, sheen, aniso, alpha, strength, sss;
    P radius;
    Texture maps[8];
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
    I emitters, bounces, pad;
};
static_assert(sizeof(Scene) == 160 && sizeof(Triangle) == 224 && sizeof(Node) == 72);
static_assert(sizeof(Material) == 400 && sizeof(Settings) == 224 && sizeof(Light) == 72);
// 返回一维工作项编号。
#ifndef LUNA_CPU
D U id() {
    return __nvvm_read_ptx_sreg_ctaid_x() * __nvvm_read_ptx_sreg_ntid_x() +
           __nvvm_read_ptx_sreg_tid_x();
}
#else
#define id() tid
#endif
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
#ifdef LUNA_CPU
    return __builtin_sqrtf(a);
#else
    float r;
    asm("sqrt.rn.f32 %0,%1;" : "=f"(r) : "f"(a));
    return r;
#endif
}
// 按长度归一化方向。
D V unit(V a) { return a * (1.f / root(dot(a, a) + 1e-30f)); }
// 取绝对值。
D float ab(float x) { return x < 0 ? -x : x; }
// 向下取整供纹理查找使用。
D int down(float v) {
#ifdef LUNA_CPU
    return int(floor(double(v)));
#else
    int r;
    asm("cvt.rmi.s32.f32 %0,%1;" : "=r"(r) : "f"(v));
    return r;
#endif
}
// 自然指数用于吸收与柔和的光源边界。
D float ex(float v) {
#ifdef LUNA_CPU
    return float(exp(double(v)));
#else
    float r;
    asm("ex2.approx.f32 %0,%1;" : "=f"(r) : "f"(v * 1.442695f));
    return r;
#endif
}
// 正弦用于圆盘采样和可选的表面扰动。
D float wave(float v) {
#ifdef LUNA_CPU
    return float(sin(double(v)));
#else
    float r;
    asm("sin.approx.f32 %0,%1;" : "=f"(r) : "f"(v));
    return r;
#endif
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
#ifdef LUNA_CPU
    return x <= 0 ? 0.f : float(pow(x, k));
#else
    if (x <= 0)
        return 0;
    float log;
    asm("lg2.approx.f32 %0,%1;" : "=f"(log) : "f"(x));
    return ex(log * k * .69314718f);
#endif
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
struct UV {
    float u, v;
};
// 按命中点重心坐标插值独立的面角 UV。
D UV coords(const Triangle &f, float a, float b) {
    return {float(f.uv[0] * (1 - a - b) + f.uv[2] * a + f.uv[4] * b),
            float(f.uv[1] * (1 - a - b) + f.uv[3] * a + f.uv[5] * b)};
}
// 在过滤之前把颜色贴图从 sRGB 解码到线性空间，数据贴图保持原值。
D float texel(U pixel, int c, bool color) {
    float x = float((pixel >> (c == 3 ? 24 : 16 - 8 * c)) & 255) / 255;
    return !color ? x : x <= .04045f ? x / 12.92f : power((x + .055f) / 1.055f, 2.4f);
}
// UV 原点在左下方，跨重复边界对四个相邻纹素做双线性插值。
D float sample(const Texture &t, UV uv, int c = 0, bool color = false) {
    if (!t.data)
        return 1;
    float x = (uv.u - down(uv.u)) * t.w - .5f, y = (1 - (uv.v - down(uv.v))) * t.h - .5f;
    int a = down(x), b = down(y);
    x -= a;
    y -= b;
    U l = (a + t.w) % t.w, r = (l + 1) % t.w, top = (b + t.h) % t.h, bot = (top + 1) % t.h;
    const U *p = t.data + top * t.w, *q = t.data + bot * t.w;
    return (1 - y) * ((1 - x) * texel(p[l], c, color) + x * texel(p[r], c, color)) +
           y * ((1 - x) * texel(q[l], c, color) + x * texel(q[r], c, color));
}
// 从 UV 梯度构造切线，并保留镜像 UV 的副切线符号。
D V frame(const Triangle &f, V n, float &sign) {
    float a = f.uv[2] - f.uv[0], b = f.uv[3] - f.uv[1];
    float c = f.uv[4] - f.uv[0], d = f.uv[5] - f.uv[1];
    float det = a * d - b * c;
    sign = 1;
    if (ab(det) < 1.e-10f)
        return tangent(n);
    V t = (vec(f.u) * d - vec(f.v) * b) * (1 / det);
    t = unit(t - n * dot(t, n));
    sign = dot(cross(n, t), (vec(f.v) * a - vec(f.u) * c) * (1 / det)) < 0 ? -1 : 1;
    return t;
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
            const Material &m = s.mats[f.material];
            if (m.alpha < 1 || m.maps[5].data || m.maps[0].data) {
                UV uv = coords(f, u, v);
                if (m.alpha * sample(m.maps[5], uv) * sample(m.maps[0], uv, 3) < .5f)
                    continue;
            }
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
    const Material &m = s.mats[f.material];
    const Texture &map = m.maps[3];
    if (map.data) {
        UV uv = coords(f, h.u, h.v);
        float sign;
        V t = frame(f, n, sign);
        V bitangent = cross(n, t) * sign;
        if (m.strength < 0) {
            // MTL bump 读取灰度高度差，norm 读取切线空间法线。
            float dx = 1.f / map.w, dy = 1.f / map.h;
            float x = sample(map, {uv.u + dx, uv.v}) - sample(map, {uv.u - dx, uv.v});
            float y = sample(map, {uv.u, uv.v + dy}) - sample(map, {uv.u, uv.v - dy});
            n = unit(n + (t * x + bitangent * y) * float(m.strength * .5));
        } else {
            V dn = (t * (2 * sample(map, uv) - 1) + bitangent * (2 * sample(map, uv, 1) - 1)) *
                   m.strength;
            n = unit(n * (2 * sample(map, uv, 2) - 1) + dn);
        }
    }
    P b = m.bump;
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
#ifdef LUNA_CPU
    accumulate(p, val);
#else
    asm volatile("red.global.add.f32 [%0], %1;" ::"l"(p), "f"(val) : "memory");
#endif
}
// 从方向光向透明物体集合发射光子。首次到达不透明面时按面积归一化并写入独立光子图。
K void photons(FRAME s THREAD) {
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
constexpr float pi = 3.14159265f;
struct Surface {
    V n, t, b;
    float diffuse, f0, ax, ay, coat, ac, sheen, emission, ao;
};
// 以金属度混合导体和电介质，旧 MTL 的 Ns 转换为微表面粗糙度。
D Surface surface(const Material &m, const Triangle &f, UV uv, V n, int c) {
    float sign, base = channel(m.kd, c) * sample(m.maps[0], uv, c, true);
    V t = frame(f, n, sign);
    float metal = sat(m.metal * sample(m.maps[2], uv));
    float rough = m.rough < 0 ? (m.maps[1].data ? 1 : root(root(2 / (m.gloss + 2)))) : m.rough;
    float a = .003f + .997f * sq(sat(rough * sample(m.maps[1], uv)));
    float aspect = root(1 - .9f * sat(m.aniso));
    float dielectric =
        sq((m.ior - 1) / (m.ior + 1)) * channel(m.ks, c) / .12f * sample(m.maps[7], uv, c, true);
    return {n,
            t,
            cross(n, t),
            base * (1 - metal),
            sat(dielectric * (1 - metal) + base * metal),
            a / aspect,
            a * aspect,
            sat(m.coat) * .25f,
            .003f + .997f * sq(sat(m.coatRough)),
            sat(m.sheen) * (1 - metal),
            channel(m.ke, c) * sample(m.maps[4], uv, c, true),
            sample(m.maps[6], uv)};
}
// Schlick 边缘反射项。
D float fifth(float f) { return sq(sq(f)) * f; }
// Smith 高度相关遮蔽函数的方向分量。
D float smith(const Surface &s, V w, float ax, float ay) {
    return root(sq(dot(w, s.n)) + sq(dot(w, s.t) * ax) + sq(dot(w, s.b) * ay));
}
// 各向异性 GGX 分布、可见性与菲涅耳项。
D float lobe(const Surface &s, V wo, V wi, V h, float ax, float ay, float F) {
    float q = sq(dot(h, s.t) / ax) + sq(dot(h, s.b) / ay) + sq(dot(h, s.n));
    float g = dot(wo, s.n) * smith(s, wi, ax, ay) + dot(wi, s.n) * smith(s, wo, ax, ay);
    return F / (2 * pi * ax * ay * q * q * g + 1.e-20f);
}
// 直接光照使用能量分配后的漫反射、镜面、织物光泽和透明涂层。
D float brdf(const Surface &s, V wo, V wi) {
    V h = unit(wo + wi);
    float edge = fifth(1 - sat(dot(wo, h))), F = s.f0 + (1 - s.f0) * edge, Fc = .04f + .96f * edge;
    float base = s.diffuse * (1 - F + s.sheen * edge) / pi + lobe(s, wo, wi, h, s.ax, s.ay, F);
    return base * (1 - s.coat * Fc) + s.coat * lobe(s, wo, wi, h, s.ac, s.ac, Fc);
}
// 根据 GGX 法线分布采样半程向量，供粗糙反射及透射使用。
D V micro(const Surface &s, float ax, float ay, U &seed) {
    float u = rng(seed), angle = 2 * pi * rng(seed), r = root(u / (1.0000001f - u));
    return unit(s.n + s.t * (ax * r * wave(angle)) + s.b * (ay * r * wave(angle + pi * .5f)));
}
// 按涂层、镜面或漫反射分量采样，用对应概率与方向密度归一化。
D float bounce(const Surface &s, V wo, V &wi, U &seed) {
    float pc = s.coat * .35f, ps = (1 - pc) * (.18f + .72f * s.f0), u = rng(seed);
    if (u >= pc + ps) {
        V r = disk(s.n, 1, seed);
        wi = unit(r + s.n * root(sat(1 - dot(r, r))));
        float edge = fifth(1 - sat(dot(wo, unit(wi + wo))));
        return s.diffuse * ((1 - s.f0) * (1 - edge) + s.sheen * edge) * s.ao *
               (1 - s.coat * (.04f + .96f * edge)) / (1 - pc - ps);
    }
    bool coat = u < pc;
    float ax = coat ? s.ac : s.ax, ay = coat ? s.ac : s.ay;
    V h = micro(s, ax, ay, seed);
    float vh = dot(wo, h), nv = dot(wo, s.n);
    wi = h * (2 * vh) - wo;
    float nl = dot(wi, s.n);
    if (nl <= 0 || vh <= 0 || nv <= 0)
        return 0;
    float edge = fifth(1 - sat(vh)), Fc = .04f + .96f * edge;
    float F = coat ? s.coat * Fc / pc : (s.f0 + (1 - s.f0) * edge) * (1 - s.coat * Fc) / ps;
    return F * 2 * vh * nl /
           (dot(h, s.n) * (nv * smith(s, wi, ax, ay) + nl * smith(s, wo, ax, ay)) + 1.e-20f);
}
// 单次自由程服从指数分布，半径使用模型空间单位。
D float flight(float radius, U &seed) {
    float x = 1.0000001f - rng(seed);
#ifdef LUNA_CPU
    return -radius * float(log(x));
#else
    float r;
    asm("lg2.approx.f32 %0,%1;" : "=f"(r) : "f"(x));
    return -radius * r * .69314718f;
#endif
}
// 从入射点向内随机游走，遇到同材质边界时改在出射点采光。
D float subsurface(const Scene &s, Hit &hit, V &p, V &n, float radius, float albedo, U &seed) {
    if (radius <= eps)
        return 1;
    V d = n * (-1), q = p + d * eps;
    float weight = 1;
    for (int i = 0; i < 32; i++) {
        float t = flight(radius, seed);
        Hit h = intersect(s, q, d, t);
        if (h.face >= 0) {
            if (s.tri[h.face].material != s.tri[hit.face].material)
                return 1;
            hit = h;
            p = q + d * h.t;
            n = normal(s, h, p, d) * (-1);
            return weight;
        }
        q = q + d * t;
        float z = rng(seed) * 2 - 1, a = 2 * pi * rng(seed), r = root(sat(1 - z * z));
        d = {r * wave(a), r * wave(a + pi * .5f), z};
        weight *= .65f + .35f * sat(albedo);
    }
    return 0;
}
// 每次命中都对可见点光源和方向光做显式采样。
D float shade(const Scene &s, Hit hit, V p, const Surface &mat, V wo, int c, U &seed) {
    const Settings &v = *s.view;
    V n = mat.n;
    float value =
        mat.emission + mat.diffuse * (mat.ao * channel(v.ambient, c) + caustic(s, hit, c));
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
        value += light * brdf(mat, wo, wi) * diffuse;
    }
    return value;
}
// 累加直接光和间接光，玻璃界面单独计数，长路径用俄罗斯轮盘终止。
D float path(const Scene &s, V p, V d, int c, U &seed) {
    I medium = 0;
    U depth = 0;
    float energy = 1, value = 0;
    for (U i = 0; i < 24 + s.bounces; i++) {
        Hit h = intersect(s, p, d);
        if (h.face < 0)
            return value + energy * environment(s, d, c);
        energy *= transmission(s, medium, c, h.t);
        p = p + d * h.t;
        const Triangle &f = s.tri[h.face];
        const Material &m = s.mats[f.material];
        V n = normal(s, h, p, d);
        Surface mat = surface(m, f, coords(f, h.u, h.v), n, c);
        if (m.opacity < 1 && rng(seed) >= m.opacity) {
            if (m.rough > 0 || m.maps[1].data) {
                V hn = micro(mat, mat.ax, mat.ay, seed);
                if (dot(hn, d) < 0)
                    n = hn;
            }
            scatter(s, m, n, d, medium, c, seed);
            continue;
        }
        V wo = d * (-1);
        if (m.sss > 0 && rng(seed) < m.sss) {
            energy *= subsurface(s, h, p, n, channel(m.radius, c), mat.diffuse, seed);
            const Triangle &out = s.tri[h.face];
            mat = surface(m, out, coords(out, h.u, h.v), n, c);
            wo = n;
        }
        value += energy * shade(s, h, p, mat, wo, c, seed);
        if (depth++ >= s.bounces)
            break;
        energy *= bounce(mat, wo, d, seed);
        if (energy <= 0)
            break;
        if (depth >= 3) {
            float prob = .05f + .9f * sat(energy);
            if (rng(seed) > prob)
                break;
            energy /= prob;
        }
        p = p + n * eps;
    }
    return value;
}
// 在相机画幅上抖动采样，共用初始随机数降低 RGB 分离产生的彩色噪声。
K void camera(FRAME s THREAD) {
    U i = id(), w = s.side;
    if (i >= w * w)
        return;
    const Settings &v = *s.view;
    V eye = vec(v.eye), sum = {};
    for (int j = 0; j < s.batch; j++) {
        // 样本序号决定随机流，改变批次大小不会改变采样位置。
        U seed = hash(i ^ hash(s.start + j + 99));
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
K void finish(FRAME s THREAD) {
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
