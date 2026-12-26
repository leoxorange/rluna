// 使用同一份路径追踪内核在 x64 CPU 上运行。只依赖 Windows 系统 API。
extern "C" {
int _fltused = 0;
double floor(double);
double exp(double);
double log(double);
double sin(double);
double pow(double, double);
using Handle = void *;
Handle CreateThread(void *, unsigned long long, unsigned (*)(void *), void *, unsigned, unsigned *);
unsigned WaitForMultipleObjects(unsigned, Handle *, int, unsigned);
int CloseHandle(Handle);
unsigned GetActiveProcessorCount(unsigned short);
}

// 多线程光子累加，使用原子比较交换避免丢失相同像素的贡献。
static void accumulate(float *p, float v) {
    auto slot = reinterpret_cast<unsigned *>(p);
    unsigned old = __atomic_load_n(slot, __ATOMIC_RELAXED);
    for (;;) {
        float sum = __builtin_bit_cast(float, old) + v;
        if (__atomic_compare_exchange_n(slot, &old, __builtin_bit_cast(unsigned, sum), false,
                                        __ATOMIC_RELAXED, __ATOMIC_RELAXED))
            return;
    }
}
#define LUNA_CPU
#include "still.cu"

struct Job {
    const Scene *s;
    U pass, next, end;
};
// 多个线程动态领取一段连续的像素，降低不同路径深度造成的负载差异。
static U work(void *context) {
    Job &j = *static_cast<Job *>(context);
    for (;;) {
        U first = __atomic_fetch_add(&j.next, 64, __ATOMIC_RELAXED);
        if (first >= j.end)
            return 0;
        U end = first + 64 < j.end ? first + 64 : j.end;
        for (U i = first; i < end; i++) {
            if (j.pass == 0)
                photons(*j.s, i);
            else if (j.pass == 1)
                camera(*j.s, i);
            else
                finish(*j.s, i);
        }
    }
}
// 只在当前批次内借用 Luna 缓冲区，返回之前等待所有任务完成。
extern "C" __declspec(dllexport) int RenderRange(const Scene *s, U pass, U first, U end) {
    if (!s || first >= end || pass > 2)
        return 0;
    Job job{s, pass, first, end};
    Handle threads[31];
    U count = 0;
    U cores = GetActiveProcessorCount(0xffff);
    if (cores > 32)
        cores = 32;
    for (U i = 1; i < cores && i * 128 < end - first; i++) {
        Handle thread = CreateThread(nullptr, 0, work, &job, 0, nullptr);
        if (thread)
            threads[count++] = thread;
    }
    work(&job);
    if (count)
        WaitForMultipleObjects(count, threads, 1, 0xffffffff);
    for (U i = 0; i < count; i++)
        CloseHandle(threads[i]);
    return 1;
}
