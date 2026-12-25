// 玻璃静物。主机传入旋转剖面和摄影参数，设备端只处理光线与能量累积。
// 不依赖 CUDA Toolkit，所有数学内建指令直接由 PTX 提供。
#define D __attribute__((device)) inline
#define K extern "C" __attribute__((global))
using U = unsigned;
using I = unsigned long long;
struct V {
    float x, y, z;
};
struct Segment {
    double r, z, R, Z, dr, dz, Dr, Dz, a, b, kind, pad;
};
struct Scene {
    float *map;
    U *pixels;
    V *sum;
    Segment *profile;
    U *preview;
    I spare, count, grid, side, samples, batch, start, photons;
    double sunX, sunY, angle, aim, zoom, glass, water;
};
static_assert(sizeof(Scene) == 160 && sizeof(Segment) == 96);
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
// 正弦用于玻璃细纹。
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

struct Hit {
    float t;
    V n;
    int next, kind;
};
// 求圆台侧壁或圆环平面的最近交点。通过介质编号排除当前区域无法到达的界面。
D Hit intersect(const Scene &s, V o, V d, int medium) {
    Hit h = {100.f, {}, 0, 0};
    float radial = o.x * d.x + o.y * d.y, rr = o.x * o.x + o.y * o.y, v = d.x * d.x + d.y * d.y;
    if ((o.z > 1.902f && d.z >= 0) || (o.z < 0.002f && d.z <= 0) ||
        (rr > 1.12f && (radial >= 0 || sq(radial) < v * (rr - 1.12f))))
        return h;
    for (int k = 0; k < s.count; k++) {
        const Segment &q = s.profile[k];
        int a = q.a, b = q.b;
        if (a != medium && b != medium)
            continue;
        float z = q.z, Z = q.Z, r = q.r, R = q.R;
        if ((d.z > 0 && o.z > z && o.z > Z) || (d.z < 0 && o.z < z && o.z < Z))
            continue;
        float dz = Z - z, dr = R - r, t, f;
        if (dz == 0) {
            if (d.z == 0)
                continue;
            t = (z - o.z) / d.z;
            if (t <= 0.000025f || t >= h.t)
                continue;
            float radius = root(sq(o.x + t * d.x) + sq(o.y + t * d.y));
            f = (radius - r) / dr;
            if (f < 0 || f > 1)
                continue;
        } else {
            float b0 = r * dz + dr * (o.z - z), bd = dr * d.z;
            float A = v * dz * dz - bd * bd, B = radial * dz * dz - b0 * bd,
                  C = rr * dz * dz - b0 * b0;
            float disc = B * B - A * C;
            if (disc < 0)
                continue;
            float Q = -B + (B > 0 ? -1 : 1) * root(disc);
            float u = Q / A, w = C / Q;
            if (u > w) {
                float swap = u;
                u = w;
                w = swap;
            }
            t = u;
            f = (o.z + t * d.z - z) / dz;
            if (t <= 0.000025f || f < 0 || f > 1) {
                t = w;
                f = (o.z + t * d.z - z) / dz;
                if (t <= 0.000025f || f < 0 || f > 1)
                    continue;
            }
            if (!(t > 0.000025f && t < h.t && f >= 0 && f <= 1))
                continue;
        }
        V pt = o + d * t;
        float radius = root(pt.x * pt.x + pt.y * pt.y + 1.e-18f);
        float slope = (float(q.dz) * (1 - f) + float(q.Dz) * f) / radius;
        V n = {pt.x * slope, pt.y * slope, -(float(q.dr) * (1 - f) + float(q.Dr) * f)};
        h = {t, unit(n), a == medium ? b : a, int(q.kind)};
    }
    return h;
}
// 色散近似，短波长在玻璃和水中的折射率略高。
D float ior(const Scene &s, int m, int c) {
    return m == 0   ? 1.f
           : m == 1 ? float(s.glass) + rgb(c, -.005f, 0, .007f)
                    : float(s.water) + rgb(c, -.003f, 0, .004f);
}
// Beer-Lambert 定律模拟厚玻璃边缘的冷色吸收。
D float attenuation(int medium, int c, float t) {
    return medium == 0
               ? 1
               : ex(-t * (medium == 1 ? rgb(c, .54f, .33f, .15f) : rgb(c, .047f, .019f, .011f)));
}
// 以非偏振菲涅耳反射率选择折射或反射，超过临界角时全反射。
D void scatter(const Scene &s, Hit h, V &p, V &d, int &m, int c, U &seed) {
    p = p + d * h.t;
    V n = h.n;
    if (h.kind != 3 && ab(n.z) < .72f) {
        float u = wave(p.x * 471.f + p.y * 597.f + p.z * .85f) +
                  .65f * wave(p.x * 831 + p.y * 467 - p.z * .97f);
        // 拉制玻璃的纵向沟纹和附着的小水滴，在法线上形成不规则折射。
        float az = p.x / (root(p.x * p.x + p.y * p.y) + ab(p.y) + .0001f);
        float coord = az * 172 + wave(p.z * 7 + az * 6) * .106f + .36f * wave(az * 23);
        int line = down(coord);
        U lineSeed = hash(line);
        float offset = coord - line - rng(lineSeed);
        float groove = ex(-sq(offset / .115f)) * (rng(lineSeed) - .5f) *
                       smooth((wave(p.z * 4 + lineSeed % 337) + .44f) * 1.3f);
        float tilt = .012f * u + .79f * groove + .0017f * wave(az * 1500 + p.z * 6);
        float j = (rng(seed) - .5f) * .0027f;
        n = unit(n + V{-p.y, p.x, 0} * tilt + V{0, 0, j});
        if (p.y > 0 && h.kind == 1) {
            float x = (az - .335f) * 28, z = (p.z - 1.615f) * 19;
            if (sq(x) + sq(z) < 1)
                n = unit(n + V{p.y * x, -p.x * x, z} * .68f);
            x = (az - .284f) * 110;
            z = (p.z - 1.192f) * 60;
            if (sq(x) + sq(z) < 1)
                n = unit(n + V{p.y * x, -p.x * x, z} * .86f);
        }
    }
    if (dot(d, n) > 0)
        n = n * (-1);
    float co = -dot(d, n);
    float eta = ior(s, m, c) / ior(s, h.next, c);
    float k = 1 - eta * eta * (1 - co * co);
    if (k > 0) {
        float ct = root(k);
        float F =
            .5f * (sq((eta * co - ct) / (eta * co + ct)) + sq((co - eta * ct) / (co + eta * ct)));
        if (rng(seed) > F) {
            d = unit(d * eta + n * (eta * co - ct));
            m = h.next;
            return;
        }
    }
    d = unit(d + n * (2 * co));
}
// 有限角直径的日光，在桌面产生渐变半影。
D V sunlight(const Scene &s, U &seed) {
    float a = 6.2831853f * rng(seed), r = .015f * root(rng(seed));
    return {float(s.sunX) + r * wave(a), float(s.sunY) + r * wave(a + 1.5707963f), -1};
}
// 在桌面光子图上累积辐照度。
D void add(float *p, float val) {
    asm volatile("red.global.add.f32 [%0], %1;" ::"l"(p), "f"(val) : "memory");
}
// 正向追踪穿过杯壁与水的日光。直接照明另算，只沉积经过镜面事件的光子。
K void photons(Scene s) {
    U i = id();
    if (i >= s.batch)
        return;
    U seed = hash(i + U(s.start));
    int c = (i + s.start) % 3;
    V d = sunlight(s, seed);
    // 窗台反射的第二束低角度日光，狭长光阑只覆盖杯身中段。
    bool secondary = rng(seed) < .4f;
    if (secondary)
        d = {d.x + .185f + (.026f * (rng(seed) - .5f)), d.y + .665f + .043f * (rng(seed) - .5f),
             -1};
    V p = V{3.6f * rng(seed) - 1.4f, 4.8f * rng(seed) - 1.35f, 0} - d * 2.f;
    d = unit(d);
    int m = 0;
    float energy = secondary ? .96f : .52f;
    bool water = false, top = false;
    for (int bounce = 0; bounce < 16; bounce++) {
        Hit h = intersect(s, p, d, m);
        if (!h.kind) {
            if (!bounce || m || d.z >= 0)
                return;
            V q = p - d * (p.z / d.z);
            if (!water)
                energy *= .08f;
            if (top)
                energy *= 3.28f;
            if (!secondary && water)
                energy *= rgb(c, 1.158f, 1.026f, .95f);
            if (secondary)
                energy *= rgb(c, 1.15f, 1.062f, .883f);
            float blur = secondary ? .018f : .012f;
            if (rng(seed) < .32f)
                blur += .158f;
            q.x += blur * (rng(seed) + rng(seed) + rng(seed) - 1.5f);
            q.y += blur * (rng(seed) + rng(seed) + rng(seed) - 1.5f);
            int x = down((q.x + 2.2f) * s.grid / 5.2f), y = down((q.y + 1.6f) * s.grid / 5.2f);
            if (U(x) < s.grid && U(y) < s.grid)
                add(s.map + 3 * (y * s.grid + x) + c, energy);
            return;
        }
        water |= m == 2;
        top |= h.kind == 3;
        if (!bounce && secondary) {
            V first = p + d * h.t;
            energy *= smooth((first.z - .58f) * 10) * smooth((1.42f - first.z) * 22);
        }
        energy *= attenuation(m, c, h.t);
        scatter(s, h, p, d, m, c, seed);
    }
}
// 双线性读取焦散辐照度，按发射面积和每个波段的光子数归一化。
D float caustic(const Scene &s, V p, int c) {
    int n = s.grid;
    float x = (p.x + 2.2f) * n / 5.2f - .5f, y = (p.y + 1.6f) * n / 5.2f - .5f;
    int i = down(x), j = down(y);
    if (U(i) >= n - 1 || U(j) >= n - 1)
        return 0;
    float *a = s.map + 3 * (j * n + i) + c;
    x -= i;
    y -= j;
    float v = (a[0] * (1 - x) + a[3] * x) * (1 - y) + (a[3 * n] * (1 - x) + a[3 * n + 3] * x) * y;
    return v * (3 * 3.6f * 4.8f * sq(n / 5.2f) / s.photons);
}
// 窗户、暗墙和顶部灯箱的环境辐射，供反射与折射射线采样。
D float room(V d, int c) {
    float sky = sat(d.z * 2);
    float win = smooth((d.z + .12f) * 20) * smooth((.83f - d.z) * 16) * smooth((-d.y + .12f) * 13);
    float bars = ab(wave(d.x * 10 + d.y * 3));
    win *= .5f + .5f * smooth((bars - .1f) * 12);
    float strip = smooth((.126f - ab(d.x - .175f)) * 40) * smooth((d.y - .4f) * 10);
    return (.196f + .216f * sky + win * .55f + strip * 3.37f) * rgb(c, .73f, .84f, .984f) +
           5 * ex(-110 * sq(1 + d.x * .63f + d.y * .48f - d.z * .61f));
}
// 桌面接收直接光、环境填充和光子焦散。窗框在后方形成偏冷的明暗分区。
D float table(const Scene &s, V p, V d, int c, U &seed) {
    V sun = sunlight(s, seed);
    float direct = intersect(s, p, sun * (-1), 0).kind ? 0.f : 1.f;
    float block = smooth((p.y + 5.94f - .74f * p.x) * 4.6f);
    float pattern = .091f * smooth((ab(wave(p.x * 4.82f + p.y * .39f)) - .34f) * 7) *
                    smooth((-p.y - 1.78f + .27f * p.x) * 3) *
                    smooth((p.y + 4.47f - .43f * p.x) * 3);
    float fill = rgb(c, .019f, .081f, .099f) * (.6f + .4f * sat(sq(p.x) + sq(p.y)));
    float bounce = ex(-sq((p.x - .47f) * .93f) - sq((p.y - .64f) * .88f));
    fill += bounce * rgb(c, .06f, .087f, .115f);
    float flash = ex(-sq((p.x + 1.38f) * 1.24f) - sq((p.y - .39f) * .62f));
    float light = rgb(c, .383f, .426f, .418f) + .245f * flash + pattern;
    float tint =
        (.708f + .292f * smooth((p.y + 3.4f) * .62f)) * (1 - .18f * smooth((p.x + .2f) * .38f));
    float window = smooth((-p.y - .6f) * .65f) * smooth((1.48f - p.x) * .42f);
    float edge = ex(-sq((root(p.x * p.x + p.y * p.y) - .446f) / .036f));
    fill += edge * .756f;
    fill += .16f * ex(-sq(p.x / .42f) - sq(p.y / .49f));
    fill += .071f * ex(-sq((p.x - .45f) * 1.5f) - sq((p.y - 1.2f) * 1.5f));
    // 细颗粒和稀疏的小孔随桌面坐标变化，折射路径也会看到相同的纹理。
    U pore = hash(U(down(p.x * 96)) ^ hash(U(down(p.y * 96))));
    float stain = wave(78 * p.x + wave(15 * p.y)) * wave(85 * p.y + wave(p.x * 8)) * .0025f;
    if (rng(pore) < .0018f)
        stain -= .118f * ex(-4 * (sq(2 * (p.x * 96 - down(p.x * 96)) - 1) +
                                  sq(2 * (p.y * 96 - down(p.y * 96)) - 1)));
    float spot = ex(-sq((p.x - .07f) / .018f)) * smooth((-p.y - 1.2f) * 3);
    fill -= spot * .162f;
    // 饱和曲线保留会聚光斑内部的层次，同时避免个别光子压过弧线细节。
    float focused = caustic(s, p, c) * .23f;
    focused = focused / (1 + .69f * focused);
    float diffuse = (fill + light * direct * tint + focused) * block +
                    stain * (fill + direct * .7f) * block +
                    window * block * rgb(c, .033f, .109f, .196f);
    // 窗棂阴影斜穿桌面，也透过曲面玻璃参与成像。
    float bar = ex(-sq((p.y + 1.61f + .396f * p.x) / .124f));
    diffuse *= 1 - bar * .81f * smooth((.95f - p.x) * 1.25f);
    diffuse += bar * rgb(c, .0f, .063f, .103f) * smooth((1 - p.x) * .9f);
    float gloss = flash * .55f * direct * sat(-d.z * 2);
    return diffuse + gloss + (1 - block) * rgb(c, .002f, .008f, .008f);
}
// 反向路径从相机出发，连接到环境、主光或带有焦散缓存的桌面。
D float path(const Scene &s, V p, V d, int c, U &seed) {
    int m = 0;
    float energy = 1;
    for (int bounce = 0; bounce < 20; bounce++) {
        Hit h = intersect(s, p, d, m);
        if (!h.kind) {
            if (m)
                return 0;
            if (d.z < -.06f && p.z > 0) {
                V q = p - d * (p.z / d.z);
                if (sq(q.x) + sq(q.y) < 144) {
                    float L = table(s, q, d, c, seed);
                    if (bounce > 0)
                        L = (L + .088f) * smooth((q.y + 6.5f) * .52f) +
                            rgb(c, .48f, .59f, .74f) * (1 - smooth((q.y + 6.5f) * .52f));
                    return energy * L;
                }
            }
            return energy * room(d, c);
        }
        // 杯沿的磨砂高光来自上方的长条柔光箱。
        if (!bounce && h.kind == 1) {
            V pos = p + d * h.t;
            float rim = smooth((pos.z - 1.701f) * 21);
            float broad = ex(-sq((h.n.x - .17f) / .38f));
            if (rim > 0 && rng(seed) < rim * (.24f + .38f * broad))
                return rgb(c, .35f, .47f, .655f) + broad * .48f;
        }
        energy *= attenuation(m, c, h.t);
        scatter(s, h, p, d, m, c, seed);
    }
    return 0;
}
// 透视相机每像素独立抖动。按批累加线性光能，避免单次提交过长。
K void camera(Scene s) {
    U i = id(), w = s.side;
    if (i >= w * w)
        return;
    U seed = hash(i ^ hash(s.start + 99));
    float si = s.angle, co = root(1 - si * si);
    V eye = {0, 10 * co, float(s.aim) + 10 * si}, sum = {};
    for (int j = 0; j < s.batch; j++) {
        float x = ((i % w + rng(seed)) / w - .464f) * 658.f / float(s.zoom);
        float y = ((i / w + rng(seed)) / w - .35f) * 658.f / float(s.zoom);
        V d = unit({x, -co + si * y, -si - co * y});
        U redSeed = seed, greenSeed = seed;
        sum.x += path(s, eye, d, 0, redSeed);
        sum.y += path(s, eye, d, 1, greenSeed);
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
