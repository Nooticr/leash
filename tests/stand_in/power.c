/* A machine whose power goes, for `tests/power_cut.rs`: loaded before the
   binary (`LD_PRELOAD`), it keeps what the disk is sure to hold.

   A disk holds for sure what was flushed: of a file, its content as it was at
   its last `fsync`; of a folder, its names as they were at its own. This keeps
   a copy of each at that moment (in POWER_STORE), counts each change of a file
   or folder under POWER_DIR, and at the POWER_AT-th one kills every process of
   the machine before the change is made. What is in the store is then what
   the next start finds, at the least.

   In the store: `now` (the count, in its first eight bytes, and the lock that
   all processes share), `cut` (where the power went), `f-INODE.GEN` (a file as
   last flushed), `d-INODE.GEN` (a folder: a line `INODE.GEN f|d NAME` for each
   name), `g-INODE` (how often the number of a file was given out). */
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/uio.h>
#include <unistd.h>

#define MANY 256

struct machine {
    long changes;
    int gone, ready, processes, pid[MANY];
    pthread_mutex_t lock;
};

static struct machine *machine;
static const char *dir, *store;
static long at;
static __thread int inside; /* our own calls are not looked at */

#define REAL(name)                      \
    static __typeof__(name) *real;      \
    if (!real)                          \
    real = dlsym(RTLD_NEXT, #name)

__attribute__((constructor)) static void begin_here(void) {
    dir = getenv("POWER_DIR");
    store = getenv("POWER_STORE");
    const char *n = getenv("POWER_AT");
    at = n ? atol(n) : 0;
    if (!dir || !store)
        return;
    inside = 1;
    char path[4096];
    snprintf(path, sizeof path, "%s/now", store);
    int fd = open(path, O_RDWR | O_CREAT | O_EXCL, 0600);
    int first = fd >= 0;
    if (first) {
        if (ftruncate(fd, sizeof *machine))
            _exit(78);
    } else {
        fd = open(path, O_RDWR);
        if (fd < 0)
            _exit(78);
    }
    machine = mmap(0, sizeof *machine, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (machine == MAP_FAILED)
        _exit(78);
    if (first) {
        pthread_mutexattr_t a;
        pthread_mutexattr_init(&a);
        pthread_mutexattr_setpshared(&a, PTHREAD_PROCESS_SHARED);
        pthread_mutexattr_setrobust(&a, PTHREAD_MUTEX_ROBUST);
        pthread_mutex_init(&machine->lock, &a);
        __sync_synchronize();
        machine->ready = 1;
    }
    while (!*(volatile int *)&machine->ready)
        usleep(100);
    int i = __sync_fetch_and_add(&machine->processes, 1);
    if (i < MANY)
        machine->pid[i] = getpid();
    inside = 0;
}

static void the_power_goes(void) {
    machine->gone = 1;
    for (int i = 0; i < machine->processes && i < MANY; i++)
        if (machine->pid[i] != getpid())
            kill(machine->pid[i], SIGKILL);
    kill(getpid(), SIGKILL);
    _exit(77);
}

static const char *path_of(int fd, char *into, size_t room) {
    char link[40];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, into, room - 1);
    if (n < 0)
        return 0;
    into[n] = 0;
    char *gone = strstr(into, " (deleted)");
    if (gone)
        *gone = 0;
    return into;
}

/* A change is about to be made: with the lock in hand from here to `done`.
   0: it is none of ours. */
static int change(const char *what, const char *path) {
    if (inside || !machine || !path)
        return 0;
    size_t n = strlen(dir);
    if (strncmp(path, dir, n) || (path[n] && path[n] != '/'))
        return 0;
    if (pthread_mutex_lock(&machine->lock) == EOWNERDEAD)
        pthread_mutex_consistent(&machine->lock);
    inside = 1;
    if (machine->gone)
        the_power_goes();
    machine->changes++;
    if (at && machine->changes >= at) {
        char say[4096];
        snprintf(say, sizeof say, "%s/cut", store);
        FILE *f = fopen(say, "w");
        if (f) {
            fprintf(f, "%ld: %s %s", machine->changes, what, path + n);
            fclose(f);
        }
        the_power_goes();
    }
    return 1;
}

static void done(int ours) {
    if (ours) {
        inside = 0;
        pthread_mutex_unlock(&machine->lock);
    }
}

/* The number of a file that is gone is given to another one. */
static long generation(ino_t inode, int another) {
    char path[4096];
    snprintf(path, sizeof path, "%s/g-%lu", store, (unsigned long)inode);
    long n = 0;
    FILE *f = fopen(path, "r");
    if (f) {
        if (fscanf(f, "%ld", &n) != 1)
            n = 0;
        fclose(f);
    }
    if (another) {
        f = fopen(path, "w");
        if (f) {
            fprintf(f, "%ld", ++n);
            fclose(f);
        }
    }
    return n;
}

static void keep(int fd) {
    struct stat s;
    char from[4096], to[4096], tmp[4200];
    if (fstat(fd, &s) || !path_of(fd, from, sizeof from))
        return;
    int folder = S_ISDIR(s.st_mode);
    snprintf(to, sizeof to, "%s/%c-%lu.%ld", store, folder ? 'd' : 'f',
             (unsigned long)s.st_ino, generation(s.st_ino, 0));
    snprintf(tmp, sizeof tmp, "%s.tmp", to);
    FILE *f = fopen(tmp, "w");
    if (!f)
        return;
    if (folder) {
        DIR *d = opendir(from);
        struct dirent *e;
        while (d && (e = readdir(d)))
            if (strcmp(e->d_name, ".") && strcmp(e->d_name, ".."))
                fprintf(f, "%lu.%ld %c %s\n", (unsigned long)e->d_ino, generation(e->d_ino, 0),
                        e->d_type == DT_DIR ? 'd' : 'f', e->d_name);
        if (d)
            closedir(d);
    } else {
        /* By its number: it may have another name by now, or none. */
        char link[40], some[65536];
        snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
        int in = open(link, O_RDONLY);
        ssize_t n;
        while (in >= 0 && (n = read(in, some, sizeof some)) > 0)
            fwrite(some, 1, n, f);
        if (in >= 0)
            close(in);
    }
    fclose(f);
    rename(tmp, to);
}

#define ON_FILE(what, fd)                                \
    char name[4096];                                     \
    int ours = !inside && fd > 2 && change(what, path_of(fd, name, sizeof name))

#define ANSWER(call)       \
    __typeof__(call) got = call; \
    int e = errno;         \
    done(ours);            \
    errno = e;             \
    return got

ssize_t write(int fd, const void *from, size_t n) {
    REAL(write);
    ON_FILE("write", fd);
    ANSWER(real(fd, from, n));
}

ssize_t writev(int fd, const struct iovec *v, int n) {
    REAL(writev);
    ON_FILE("write", fd);
    ANSWER(real(fd, v, n));
}

int ftruncate64(int fd, off64_t n) {
    REAL(ftruncate64);
    ON_FILE("cut", fd);
    ANSWER(real(fd, n));
}

/* (The real one is not called: the test asks what was flushed, and is quick.) */
static int flush(int fd) {
    ON_FILE("flush", fd);
    if (ours)
        keep(fd);
    done(ours);
    return 0;
}

int fsync(int fd) { return flush(fd); }
int fdatasync(int fd) { return flush(fd); }

int rename(const char *from, const char *to) {
    REAL(rename);
    int ours = change("rename to", to);
    ANSWER(real(from, to));
}

int link(const char *from, const char *to) {
    REAL(link);
    int ours = change("link", to);
    ANSWER(real(from, to));
}

int linkat(int a, const char *from, int b, const char *to, int flags) {
    REAL(linkat);
    int ours = change("link", to);
    ANSWER(real(a, from, b, to, flags));
}

int unlink(const char *path) {
    REAL(unlink);
    int ours = change("remove", path);
    ANSWER(real(path));
}

int mkdir(const char *path, mode_t mode) {
    REAL(mkdir);
    int ours = change("make folder", path);
    int got = real(path, mode), e = errno;
    struct stat s;
    if (ours && !got && !stat(path, &s))
        generation(s.st_ino, 1);
    done(ours);
    errno = e;
    return got;
}

#define OPEN(name)                                                     \
    int name(const char *path, int flags, ...) {                       \
        REAL(name);                                                    \
        mode_t mode = 0;                                               \
        if (flags & (O_CREAT | O_TMPFILE)) {                           \
            va_list more;                                              \
            va_start(more, flags);                                     \
            mode = va_arg(more, mode_t);                               \
            va_end(more);                                              \
        }                                                              \
        int new = !inside && (flags & O_CREAT) && access(path, F_OK); \
        int ours = new ? change("make", path)                          \
                       : flags & O_TRUNC ? change("empty", path) : 0;  \
        int got = real(path, flags, mode), e = errno;                  \
        struct stat s;                                                 \
        if (ours && new && got >= 0 && !fstat(got, &s))                \
            generation(s.st_ino, 1);                                   \
        done(ours);                                                    \
        errno = e;                                                     \
        return got;                                                    \
    }

OPEN(open)
OPEN(open64)
