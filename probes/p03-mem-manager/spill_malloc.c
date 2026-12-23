/* P-03 probe: LD_PRELOAD host memory manager ("landlord").
 *
 * Interposes malloc/free/realloc/calloc so the client binary is unmodified.
 * Allocations >= 1 MiB are backed by a fresh file in ZKS_SPILL_DIR
 * (default /tmp/zksandbox-memprobe) via mmap(MAP_SHARED); smaller ones
 * stay on the C heap. Files are unlinked right after mmap, so space is
 * released when the mapping is munmapped (or the process exits).
 *
 * Run under a cgroup v2 MemoryMax cap to force transparent writeback.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <malloc.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

extern void *__libc_malloc(size_t);
extern void __libc_free(void *);
extern void *__libc_realloc(void *, size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_memalign(size_t, size_t);

#define THRESHOLD (1u << 20)
#define PAGE 4096u
#define HDR 4096u
#define BIG_MAGIC UINT64_C(0x5A4B5350494C4C21)   /* "ZKSPILL!" */
#define SMALL_MAGIC UINT64_C(0x5A4B534D414C4C21) /* "ZKSMALL!" */
#define ALIGN_MAGIC UINT64_C(0x5A4B414C49474E21) /* "ZKALIGN!" */
#define SMALL_HDR 16u

typedef struct {
    uint64_t magic;
    uint64_t size;
} small_hdr;

typedef struct {
    uint64_t magic;
    void *base;
} align_hdr;

typedef struct {
    uint64_t magic;
    size_t map_len;
    size_t size;
} big_hdr;

static _Atomic uint64_t next_id = 1;
static _Atomic uint64_t stat_big_allocs = 0;
static _Atomic uint64_t stat_big_bytes = 0;
static _Atomic uint64_t stat_live_bytes = 0;
static _Atomic uint64_t stat_live_peak = 0;

static void spill_stats(void) {
    const char *on = getenv("ZKS_SPILL_STATS");
    if (!on || !*on) return;
    fprintf(stderr,
            "[spill] big_allocs=%llu total_bytes=%llu peak_live_bytes=%llu map_live_bytes=%llu\n",
            (unsigned long long)atomic_load(&stat_big_allocs),
            (unsigned long long)atomic_load(&stat_big_bytes),
            (unsigned long long)atomic_load(&stat_live_peak),
            (unsigned long long)atomic_load(&stat_live_bytes));
}

__attribute__((constructor)) static void spill_init(void) { atexit(spill_stats); }

static void live_add(uint64_t n) {
    uint64_t cur = atomic_fetch_add(&stat_live_bytes, n) + n;
    uint64_t peak = atomic_load(&stat_live_peak);
    while (cur > peak && !atomic_compare_exchange_weak(&stat_live_peak, &peak, cur)) {}
}

static void live_sub(uint64_t n) { atomic_fetch_sub(&stat_live_bytes, n); }

static void *big_alloc(size_t size) {
    size_t map_len = (HDR + size + PAGE - 1) & ~(size_t)(PAGE - 1);
    const char *dir = getenv("ZKS_SPILL_DIR");
    if (!dir || !*dir) dir = "/tmp/zksandbox-memprobe";
    mkdir(dir, 0700);
    char path[300];
    unsigned long long id = next_id++;
    snprintf(path, sizeof path, "%s/zks-%d-%llu.bin", dir, (int)getpid(), id);
    int fd = open(path, O_RDWR | O_CREAT | O_TRUNC, 0600);
    if (fd < 0) return NULL;
    if (ftruncate(fd, (off_t)map_len) != 0) {
        close(fd);
        unlink(path);
        return NULL;
    }
    void *base = mmap(NULL, map_len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    unlink(path);
    if (base == MAP_FAILED) return NULL;
    big_hdr *h = (big_hdr *)base;
    h->magic = BIG_MAGIC;
    h->map_len = map_len;
    h->size = size;
    atomic_fetch_add(&stat_big_allocs, 1);
    atomic_fetch_add(&stat_big_bytes, size);
    live_add(size);
    return (char *)base + HDR;
}

static void *small_alloc(size_t size) {
    void *base = __libc_malloc(size + SMALL_HDR);
    if (!base) return NULL;
    small_hdr *h = (small_hdr *)base;
    h->magic = SMALL_MAGIC;
    h->size = size;
    return (char *)base + SMALL_HDR;
}

static void *aligned_alloc_impl(size_t alignment, size_t size) {
    if (alignment <= SMALL_HDR) return malloc(size);
    if (size >= THRESHOLD && alignment <= PAGE) return big_alloc(size);
    if (alignment > PAGE) return __libc_memalign(alignment, size);
    size_t extra = alignment + SMALL_HDR;
    if (size > SIZE_MAX - extra) return NULL;
    void *base = __libc_memalign(alignment, size + extra);
    if (!base) return NULL;
    uintptr_t p = ((uintptr_t)base + SMALL_HDR + alignment - 1) & ~(uintptr_t)(alignment - 1);
    align_hdr *h = (align_hdr *)(p - SMALL_HDR);
    h->magic = ALIGN_MAGIC;
    h->base = base;
    return (void *)p;
}

void *malloc(size_t size) {
    if (size >= THRESHOLD) return big_alloc(size);
    return small_alloc(size);
}

void free(void *p) {
    if (!p) return;
    small_hdr *sh = (small_hdr *)((char *)p - SMALL_HDR);
    if (sh->magic == SMALL_MAGIC) {
        sh->magic = 0;
        __libc_free(sh);
        return;
    }
    if (sh->magic == ALIGN_MAGIC) {
        align_hdr *ah = (align_hdr *)sh;
        ah->magic = 0;
        __libc_free(ah->base);
        return;
    }
    big_hdr *bh = (big_hdr *)((char *)p - HDR);
    if (bh->magic == BIG_MAGIC) {
        size_t len = bh->map_len;
        size_t sz = bh->size;
        bh->magic = 0;
        live_sub(sz);
        munmap(bh, len);
        return;
    }
    __libc_free(p);
}

void *realloc(void *p, size_t size) {
    if (!p) return malloc(size);
    small_hdr *sh = (small_hdr *)((char *)p - SMALL_HDR);
    if (sh->magic == ALIGN_MAGIC) {
        align_hdr *ah = (align_hdr *)sh;
        size_t old = malloc_usable_size(ah->base);
        void *np = malloc(size);
        if (!np) return NULL;
        memcpy(np, p, old < size ? old : size);
        ah->magic = 0;
        __libc_free(ah->base);
        return np;
    }
    if (sh->magic == SMALL_MAGIC) {
        size_t old = sh->size;
        if (size >= THRESHOLD) {
            void *np = big_alloc(size);
            if (!np) return NULL;
            memcpy(np, p, old < size ? old : size);
            sh->magic = 0;
            __libc_free(sh);
            return np;
        }
        void *nb = __libc_realloc(sh, size + SMALL_HDR);
        if (!nb) return NULL;
        ((small_hdr *)nb)->magic = SMALL_MAGIC;
        ((small_hdr *)nb)->size = size;
        return (char *)nb + SMALL_HDR;
    }
    big_hdr *bh = (big_hdr *)((char *)p - HDR);
    if (bh->magic == BIG_MAGIC) {
        size_t old = bh->size;
        if (size >= THRESHOLD && HDR + size <= bh->map_len) {
            size_t old_size = bh->size;
            bh->size = size;
            if (size >= old_size) live_add(size - old_size);
            else live_sub(old_size - size);
            return p;
        }
        if (size >= THRESHOLD) {
            void *np = big_alloc(size);
            if (!np) return NULL;
            memcpy(np, p, old < size ? old : size);
            free(p);
            return np;
        }
        void *np = small_alloc(size);
        if (!np) return NULL;
        memcpy(np, p, old < size ? old : size);
        free(p);
        return np;
    }
    return __libc_realloc(p, size);
}

void *calloc(size_t n, size_t size) {
    if (size && n > SIZE_MAX / size) return NULL;
    size_t total = n * size;
    if (total >= THRESHOLD) return big_alloc(total); /* fresh file => zero */
    void *p = small_alloc(total);
    if (p) memset(p, 0, total);
    return p;
}

void *memalign(size_t alignment, size_t size) { return aligned_alloc_impl(alignment, size); }

void *aligned_alloc(size_t alignment, size_t size) { return aligned_alloc_impl(alignment, size); }

int posix_memalign(void **memptr, size_t alignment, size_t size) {
    if (alignment < sizeof(void *) || (alignment & (alignment - 1)) != 0) return EINVAL;
    void *p = aligned_alloc_impl(alignment, size);
    if (!p) return ENOMEM;
    *memptr = p;
    return 0;
}
