#define _GNU_SOURCE
#include "fs.h"

#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <unistd.h>

#ifndef AT_EMPTY_PATH
#define AT_EMPTY_PATH 0x1000
#endif

#ifndef O_TMPFILE
#define O_TMPFILE (__O_TMPFILE | O_DIRECTORY)
#endif

static int notif_valid(int listener, __u64 id) {
    return ioctl(listener, SECCOMP_IOCTL_NOTIF_ID_VALID, &id) == 0;
}

static int send_reply(int listener, __u64 id, __s64 val, int err) {
    struct seccomp_notif_resp resp = {
        .id = id,
        .val = err ? 0 : val,
        .error = err ? -err : 0,
        .flags = 0,
    };
    if (ioctl(listener, SECCOMP_IOCTL_NOTIF_SEND, &resp) < 0) {
        if (errno == ENOENT || errno == EINTR) return 0;
        return -1;
    }
    return 0;
}

static int send_addfd(int listener, __u64 id, int srcfd, int open_flags) {
    struct seccomp_notif_addfd add = {
        .id = id,
        .flags = SECCOMP_ADDFD_FLAG_SEND,
        .srcfd = (__u32)srcfd,
        .newfd = 0,
        .newfd_flags = (open_flags & O_CLOEXEC) ? O_CLOEXEC : 0,
    };
    int rc = ioctl(listener, SECCOMP_IOCTL_NOTIF_ADDFD, &add);
    int saved = errno;
    close(srcfd);
    if (rc < 0) {
        if (saved == ENOENT || saved == EINTR) return 0;
        /* Fallback error reply if ADDFD failed (e.g. EMFILE in tracee). */
        return send_reply(listener, id, 0, saved ? saved : EPERM);
    }
    return 0;
}

static bool read_tracee_string(pid_t pid, __u64 addr, char *out, size_t cap) {
    if (!addr || cap < 2) return false;
    size_t total = 0;
    while (total + 1 < cap) {
        size_t page_rem = 4096 - (size_t)((addr + total) & 4095);
        size_t want = cap - 1 - total;
        if (want > page_rem) want = page_rem;
        struct iovec local = {out + total, want};
        struct iovec remote = {(void *)(uintptr_t)(addr + total), want};
        ssize_t got = process_vm_readv(pid, &local, 1, &remote, 1, 0);
        if (got <= 0) return false;
        void *nul = memchr(out + total, '\0', (size_t)got);
        if (nul) return true;
        total += (size_t)got;
    }
    return false;
}

static bool read_tracee_bytes(pid_t pid, __u64 addr, void *out, size_t len) {
    if (!addr || len == 0) return false;
    struct iovec local = {out, len};
    struct iovec remote = {(void *)(uintptr_t)addr, len};
    ssize_t got = process_vm_readv(pid, &local, 1, &remote, 1, 0);
    return got == (ssize_t)len;
}

static mode_t read_tracee_umask(pid_t pid) {
    char proc[64];
    snprintf(proc, sizeof(proc), "/proc/%d/status", (int)pid);
    FILE *fp = fopen(proc, "re");
    if (!fp) return 0022;
    char line[256];
    mode_t umask_val = 0022;
    while (fgets(line, sizeof(line), fp)) {
        if (strncmp(line, "Umask:", 6) == 0) {
            unsigned int v = 0022;
            if (sscanf(line + 6, "%o", &v) == 1) {
                umask_val = (mode_t)(v & 0777);
            }
            break;
        }
    }
    fclose(fp);
    return umask_val;
}

static bool is_digits(const char *s, size_t len) {
    if (len == 0) return false;
    for (size_t i = 0; i < len; ++i) {
        if (!isdigit((unsigned char)s[i])) return false;
    }
    return true;
}

static bool is_forbidden_proc_path(const char *logical, pid_t supervisor_pid) {
    if (strncmp(logical, "/proc/", 6) != 0) return false;
    const char *p = logical + 6;
    const char *slash = strchr(p, '/');
    size_t len = slash ? (size_t)(slash - p) : strlen(p);
    if (!is_digits(p, len)) return false;

    char pid_str[32];
    if (len >= sizeof(pid_str)) return false;
    memcpy(pid_str, p, len);
    pid_str[len] = '\0';
    long target_pid = strtol(pid_str, NULL, 10);
    if (target_pid == (long)supervisor_pid) return true;

    if (slash && strcmp(slash, "/mem") == 0) return true;
    return false;
}

/* Match /proc/<digits>/fd/<digits> and return target_pid and target_fd. */
static bool parse_proc_fd_path(const char *logical, pid_t *out_pid, int *out_fd) {
    if (strncmp(logical, "/proc/", 6) != 0) return false;
    const char *p = logical + 6;
    const char *s1 = strchr(p, '/');
    if (!s1 || !is_digits(p, (size_t)(s1 - p))) return false;
    if (strncmp(s1, "/fd/", 4) != 0) return false;
    const char *fd_s = s1 + 4;
    size_t fd_len = strlen(fd_s);
    if (!is_digits(fd_s, fd_len)) return false;

    *out_pid = (pid_t)strtol(p, NULL, 10);
    *out_fd = (int)strtol(fd_s, NULL, 10);
    return true;
}

static bool rewrite_magic_path(pid_t pid, const char *raw, char *out, size_t cap) {
    if (strcmp(raw, "/proc/self") == 0) {
        return snprintf(out, cap, "/proc/%d", (int)pid) < (int)cap;
    }
    if (strncmp(raw, "/proc/self/", 11) == 0) {
        return snprintf(out, cap, "/proc/%d/%s", (int)pid, raw + 11) < (int)cap;
    }
    if (strcmp(raw, "/proc/thread-self") == 0) {
        return snprintf(out, cap, "/proc/%d", (int)pid) < (int)cap;
    }
    if (strncmp(raw, "/proc/thread-self/", 18) == 0) {
        return snprintf(out, cap, "/proc/%d/%s", (int)pid, raw + 18) < (int)cap;
    }
    if (strcmp(raw, "/dev/stdin") == 0) {
        return snprintf(out, cap, "/proc/%d/fd/0", (int)pid) < (int)cap;
    }
    if (strcmp(raw, "/dev/stdout") == 0) {
        return snprintf(out, cap, "/proc/%d/fd/1", (int)pid) < (int)cap;
    }
    if (strcmp(raw, "/dev/stderr") == 0) {
        return snprintf(out, cap, "/proc/%d/fd/2", (int)pid) < (int)cap;
    }
    if (strncmp(raw, "/dev/fd/", 8) == 0) {
        return snprintf(out, cap, "/proc/%d/fd/%s", (int)pid, raw + 8) < (int)cap;
    }
    return snprintf(out, cap, "%s", raw) < (int)cap;
}

static int get_dirfd_path(pid_t pid, int dirfd, char *out, size_t cap) {
    char proc[64];
    if (dirfd == AT_FDCWD) {
        snprintf(proc, sizeof(proc), "/proc/%d/cwd", (int)pid);
    } else if (dirfd >= 0) {
        snprintf(proc, sizeof(proc), "/proc/%d/fd/%d", (int)pid, dirfd);
    } else {
        return -EBADF;
    }
    ssize_t len = readlink(proc, out, cap - 1);
    if (len < 0) {
        int e = errno;
        return -(e == ENOENT && dirfd != AT_FDCWD ? EBADF : e);
    }
    if ((size_t)len >= cap) return -ENAMETOOLONG;
    out[len] = '\0';
    if (out[0] != '/') return -ENOTDIR;
    return 0;
}

/* Open a host directory path component-by-component without following symlinks. */
static int pin_host_dir(const char *host_dir) {
    if (!host_dir || host_dir[0] != '/') return -EINVAL;
    int fd = open("/", O_PATH | O_DIRECTORY | O_CLOEXEC);
    if (fd < 0) return -errno;
    if (strcmp(host_dir, "/") == 0) return fd;

    const char *p = host_dir + 1;
    while (*p) {
        while (*p == '/') p++;
        if (!*p) break;
        const char *start = p;
        while (*p && *p != '/') p++;
        size_t len = (size_t)(p - start);
        if (len > NAME_MAX) {
            close(fd);
            return -ENAMETOOLONG;
        }
        char comp[NAME_MAX + 1];
        memcpy(comp, start, len);
        comp[len] = '\0';
        int next = openat(fd, comp, O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        int e = errno;
        close(fd);
        if (next < 0) return -e;
        fd = next;
    }
    return fd;
}

struct resolved_target {
    char logical[PATH_MAX];
    char host[PATH_MAX];
    const struct mount_rule *rule;
    int parent_fd;
    char leaf[NAME_MAX + 1];
    bool is_root;
};

static void resolved_close(struct resolved_target *t) {
    if (t->parent_fd >= 0) {
        close(t->parent_fd);
        t->parent_fd = -1;
    }
}

static int resolve_target(const struct bwrap_config *cfg, pid_t supervisor_pid,
                          pid_t tracee_pid, int dirfd, const char *raw_path,
                          bool follow_final, bool allow_missing_final,
                          struct resolved_target *out) {
    memset(out, 0, sizeof(*out));
    out->parent_fd = -1;

    if (!raw_path || !raw_path[0]) return -ENOENT;

    char rewritten[PATH_MAX];
    if (!rewrite_magic_path(tracee_pid, raw_path, rewritten, sizeof(rewritten))) {
        return -ENAMETOOLONG;
    }

    bool trailing_slash = false;
    size_t rlen = strlen(rewritten);
    if (rlen > 1 && rewritten[rlen - 1] == '/') {
        trailing_slash = true;
    }

    char pending[PATH_MAX];
    if (rewritten[0] == '/') {
        snprintf(pending, sizeof(pending), "%s", rewritten);
    } else {
        char base[PATH_MAX];
        int rc = get_dirfd_path(tracee_pid, dirfd, base, sizeof(base));
        if (rc < 0) return rc;
        if (strcmp(base, "/") == 0) {
            if (snprintf(pending, sizeof(pending), "/%s", rewritten) >= (int)sizeof(pending)) {
                return -ENAMETOOLONG;
            }
        } else {
            if (snprintf(pending, sizeof(pending), "%s/%s", base, rewritten) >=
                (int)sizeof(pending)) {
                return -ENAMETOOLONG;
            }
        }
    }

    int symlinks = 0;

    while (true) {
        char cur[PATH_MAX];
        cur[0] = '/';
        cur[1] = '\0';

        const char *p = pending;
        while (*p == '/') p++;

        if (!*p) {
            const struct mount_rule *rule = policy_lookup(cfg, "/");
            if (!rule) return -ENOENT;
            if (rule->kind == RULE_TMPFS_DENY) return -EACCES;
            char host[PATH_MAX];
            if (!policy_map_to_host(rule, "/", host, sizeof(host))) return -ENAMETOOLONG;
            int fd = pin_host_dir(host);
            if (fd < 0) return fd;
            snprintf(out->logical, sizeof(out->logical), "/");
            snprintf(out->host, sizeof(out->host), "%s", host);
            out->rule = rule;
            out->parent_fd = fd;
            out->leaf[0] = '\0';
            out->is_root = true;
            return 0;
        }

        bool restarted = false;

        while (*p) {
            const char *start = p;
            while (*p && *p != '/') p++;
            size_t len = (size_t)(p - start);
            while (*p == '/') p++;
            bool is_last = (*p == '\0');

            if (len == 1 && start[0] == '.') {
                if (is_last) break;
                continue;
            }
            if (len == 2 && start[0] == '.' && start[1] == '.') {
                if (strcmp(cur, "/") != 0) {
                    char *sl = strrchr(cur, '/');
                    if (sl == cur) cur[1] = '\0';
                    else if (sl) *sl = '\0';
                }
                if (is_last) break;
                continue;
            }
            if (len > NAME_MAX) return -ENAMETOOLONG;

            char comp[NAME_MAX + 1];
            memcpy(comp, start, len);
            comp[len] = '\0';

            char next_logical[PATH_MAX];
            if (strcmp(cur, "/") == 0) {
                if (snprintf(next_logical, sizeof(next_logical), "/%s", comp) >=
                    (int)sizeof(next_logical)) {
                    return -ENAMETOOLONG;
                }
            } else {
                if (snprintf(next_logical, sizeof(next_logical), "%s/%s", cur, comp) >=
                    (int)sizeof(next_logical)) {
                    return -ENAMETOOLONG;
                }
            }

            if (is_forbidden_proc_path(next_logical, supervisor_pid)) return -EACCES;

            const struct mount_rule *rule = policy_lookup(cfg, next_logical);
            if (!rule) return -ENOENT;
            if (rule->kind == RULE_TMPFS_DENY) return -EACCES;

            char host_next[PATH_MAX];
            if (!policy_map_to_host(rule, next_logical, host_next, sizeof(host_next))) {
                return -ENAMETOOLONG;
            }

            /* Determine host parent and leaf for next_logical. */
            char host_parent[PATH_MAX];
            char host_leaf[NAME_MAX + 1];
            if (strcmp(host_next, "/") == 0) {
                snprintf(host_parent, sizeof(host_parent), "/");
                host_leaf[0] = '\0';
            } else {
                char *sl = strrchr(host_next, '/');
                if (!sl) return -EINVAL;
                size_t leaf_len = strlen(sl + 1);
                if (leaf_len > NAME_MAX) return -ENAMETOOLONG;
                memcpy(host_leaf, sl + 1, leaf_len + 1);
                if (sl == host_next) {
                    snprintf(host_parent, sizeof(host_parent), "/");
                } else {
                    size_t plen = (size_t)(sl - host_next);
                    memcpy(host_parent, host_next, plen);
                    host_parent[plen] = '\0';
                }
            }

            bool must_follow = (!is_last) || follow_final || trailing_slash;

            int pfd = pin_host_dir(host_parent);
            if (pfd < 0) return pfd;

            if (host_leaf[0] == '\0') {
                if (is_last) {
                    snprintf(out->logical, sizeof(out->logical), "%s", next_logical);
                    snprintf(out->host, sizeof(out->host), "%s", host_next);
                    out->rule = rule;
                    out->parent_fd = pfd;
                    out->leaf[0] = '\0';
                    out->is_root = true;
                    return 0;
                }
                close(pfd);
                snprintf(cur, sizeof(cur), "%s", next_logical);
                continue;
            }

            if (!must_follow) {
                snprintf(out->logical, sizeof(out->logical), "%s", next_logical);
                snprintf(out->host, sizeof(out->host), "%s", host_next);
                out->rule = rule;
                out->parent_fd = pfd;
                snprintf(out->leaf, sizeof(out->leaf), "%s", host_leaf);
                out->is_root = false;
                return 0;
            }

            int probed = openat(pfd, host_leaf, O_PATH | O_NOFOLLOW | O_CLOEXEC);
            if (probed < 0) {
                int e = errno;
                if (is_last && e == ENOENT && allow_missing_final) {
                    snprintf(out->logical, sizeof(out->logical), "%s", next_logical);
                    snprintf(out->host, sizeof(out->host), "%s", host_next);
                    out->rule = rule;
                    out->parent_fd = pfd;
                    snprintf(out->leaf, sizeof(out->leaf), "%s", host_leaf);
                    out->is_root = false;
                    return 0;
                }
                close(pfd);
                return -e;
            }

            struct stat st;
            if (fstat(probed, &st) < 0) {
                int e = errno;
                close(probed);
                close(pfd);
                return -e;
            }

            if (S_ISLNK(st.st_mode)) {
                char linkbuf[PATH_MAX];
                ssize_t llen = readlinkat(pfd, host_leaf, linkbuf, sizeof(linkbuf) - 1);
                int e = errno;
                close(probed);
                close(pfd);
                if (llen < 0) return -e;
                linkbuf[llen] = '\0';
                if (++symlinks > 40) return -ELOOP;

                char rebuilt[PATH_MAX];
                if (linkbuf[0] == '/') {
                    if (is_last) {
                        snprintf(rebuilt, sizeof(rebuilt), "%s", linkbuf);
                    } else if (snprintf(rebuilt, sizeof(rebuilt), "%s/%s", linkbuf, p) >=
                               (int)sizeof(rebuilt)) {
                        return -ENAMETOOLONG;
                    }
                } else {
                    if (strcmp(cur, "/") == 0) {
                        if (is_last) {
                            if (snprintf(rebuilt, sizeof(rebuilt), "/%s", linkbuf) >=
                                (int)sizeof(rebuilt)) return -ENAMETOOLONG;
                        } else if (snprintf(rebuilt, sizeof(rebuilt), "/%s/%s", linkbuf, p) >=
                                   (int)sizeof(rebuilt)) {
                            return -ENAMETOOLONG;
                        }
                    } else {
                        if (is_last) {
                            if (snprintf(rebuilt, sizeof(rebuilt), "%s/%s", cur, linkbuf) >=
                                (int)sizeof(rebuilt)) return -ENAMETOOLONG;
                        } else if (snprintf(rebuilt, sizeof(rebuilt), "%s/%s/%s", cur, linkbuf,
                                            p) >= (int)sizeof(rebuilt)) {
                            return -ENAMETOOLONG;
                        }
                    }
                }
                snprintf(pending, sizeof(pending), "%s", rebuilt);
                restarted = true;
                break;
            }

            close(probed);
            if (!is_last) {
                close(pfd);
                if (!S_ISDIR(st.st_mode)) return -ENOTDIR;
                snprintf(cur, sizeof(cur), "%s", next_logical);
            } else {
                if (trailing_slash && !S_ISDIR(st.st_mode)) {
                    close(pfd);
                    return -ENOTDIR;
                }
                snprintf(out->logical, sizeof(out->logical), "%s", next_logical);
                snprintf(out->host, sizeof(out->host), "%s", host_next);
                out->rule = rule;
                out->parent_fd = pfd;
                snprintf(out->leaf, sizeof(out->leaf), "%s", host_leaf);
                out->is_root = false;
                return 0;
            }
        }

        if (restarted) continue;

        /* Path ended on "." or ".." so `cur` is the final directory. */
        const struct mount_rule *rule = policy_lookup(cfg, cur);
        if (!rule) return -ENOENT;
        if (rule->kind == RULE_TMPFS_DENY) return -EACCES;
        char host[PATH_MAX];
        if (!policy_map_to_host(rule, cur, host, sizeof(host))) return -ENAMETOOLONG;
        int fd = pin_host_dir(host);
        if (fd < 0) return fd;
        snprintf(out->logical, sizeof(out->logical), "%s", cur);
        snprintf(out->host, sizeof(out->host), "%s", host);
        out->rule = rule;
        out->parent_fd = fd;
        out->leaf[0] = '\0';
        out->is_root = true;
        return 0;
    }
}

struct fifo_open_job {
    int listener;
    __u64 id;
    int pinned_fd;
    int open_flags;
};

static void *fifo_open_thread(void *arg) {
    struct fifo_open_job *job = arg;
    char fdpath[64];
    snprintf(fdpath, sizeof(fdpath), "/proc/self/fd/%d", job->pinned_fd);
    int opened = open(fdpath, (job->open_flags & ~(O_CREAT | O_EXCL | O_NOFOLLOW)) | O_CLOEXEC);
    int e = errno;
    close(job->pinned_fd);
    if (opened >= 0) {
        send_addfd(job->listener, job->id, opened, job->open_flags);
    } else {
        send_reply(job->listener, job->id, 0, e);
    }
    free(job);
    return NULL;
}

static int handle_proc_fd_open(int listener, __u64 id, pid_t supervisor_pid,
                               const struct bwrap_config *cfg,
                               const char *logical, int flags, bool is_mutation) {
    pid_t tpid = 0;
    int tfd = -1;
    if (!parse_proc_fd_path(logical, &tpid, &tfd)) return 1; /* Not a /proc/pid/fd/n path */
    if (tpid == supervisor_pid) return send_reply(listener, id, 0, EACCES);

    char linkbuf[PATH_MAX];
    ssize_t llen = readlink(logical, linkbuf, sizeof(linkbuf) - 1);
    if (llen < 0) return send_reply(listener, id, 0, errno);
    linkbuf[llen] = '\0';

    bool special = (strncmp(linkbuf, "pipe:[", 6) == 0 ||
                    strncmp(linkbuf, "socket:[", 8) == 0 ||
                    strncmp(linkbuf, "anon_inode:[", 12) == 0 ||
                    strncmp(linkbuf, "/memfd:", 7) == 0 ||
                    policy_is_safe_dev_write(linkbuf));
    if (!special) {
        char check_path[PATH_MAX];
        snprintf(check_path, sizeof(check_path), "%s", linkbuf);
        size_t clen = strlen(check_path);
        const char *del = " (deleted)";
        size_t dlen = strlen(del);
        if (clen > dlen && strcmp(check_path + clen - dlen, del) == 0) {
            check_path[clen - dlen] = '\0';
        }
        if (check_path[0] != '/') return send_reply(listener, id, 0, EPERM);
        if (is_forbidden_proc_path(check_path, supervisor_pid)) {
            return send_reply(listener, id, 0, EACCES);
        }
        const struct mount_rule *rule = policy_lookup(cfg, check_path);
        if (!rule) return send_reply(listener, id, 0, ENOENT);
        if (rule->kind == RULE_TMPFS_DENY) return send_reply(listener, id, 0, EACCES);
        if (is_mutation && !rule->writable) return send_reply(listener, id, 0, EROFS);
    }

    int fd = open(logical, (flags & ~(O_CREAT | O_EXCL | O_NOFOLLOW)) | O_CLOEXEC);
    if (fd < 0) return send_reply(listener, id, 0, errno);
    return send_addfd(listener, id, fd, flags);
}

static int handle_open(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                       const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                       int flags, mode_t mode) {
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    bool is_path_only = (flags & O_PATH) != 0;
    bool is_tmpfile = !is_path_only && ((flags & O_TMPFILE) == O_TMPFILE);
    bool is_mutation = !is_path_only &&
                       (((flags & O_ACCMODE) != O_RDONLY) ||
                        (flags & (O_CREAT | O_TRUNC | O_APPEND)) != 0 ||
                        is_tmpfile);

    /* Handle /proc/self/fd/N, /dev/fd/N, /dev/stdin, etc. directly before symlink walk. */
    char rewritten[PATH_MAX];
    if (rewrite_magic_path(req->pid, raw_path, rewritten, sizeof(rewritten)) &&
        rewritten[0] == '/') {
        char norm[PATH_MAX];
        if (policy_normalize_path(rewritten, norm, sizeof(norm))) {
            int proc_rc = handle_proc_fd_open(listener, req->id, supervisor_pid, cfg,
                                              norm, flags, is_mutation);
            if (proc_rc <= 0) return proc_rc;
        }
    }

    bool nofollow = (flags & O_NOFOLLOW) != 0;
    bool follow_final = !nofollow && !(flags & O_CREAT && flags & O_EXCL);
    bool allow_missing = (flags & O_CREAT) != 0;

    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            follow_final, allow_missing, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    if (!notif_valid(listener, req->id)) {
        resolved_close(&target);
        return 0;
    }

    if (target.rule->kind == RULE_TMPFS_DENY) {
        resolved_close(&target);
        return send_reply(listener, req->id, 0, EACCES);
    }

    if (is_mutation) {
        if (target.rule->kind == RULE_DEV) {
            if (!policy_is_safe_dev_write(target.logical)) {
                resolved_close(&target);
                return send_reply(listener, req->id, 0, EROFS);
            }
            if ((flags & (O_CREAT | O_EXCL)) == (O_CREAT | O_EXCL)) {
                resolved_close(&target);
                return send_reply(listener, req->id, 0, EEXIST);
            }
        } else if (!target.rule->writable) {
            resolved_close(&target);
            return send_reply(listener, req->id, 0, EROFS);
        }
    }

    if (is_tmpfile) {
        mode_t um = read_tracee_umask(req->pid);
        int dir_fd = target.is_root
            ? fcntl(target.parent_fd, F_DUPFD_CLOEXEC, 0)
            : openat(target.parent_fd, target.leaf, O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        int e = errno;
        resolved_close(&target);
        if (dir_fd < 0) return send_reply(listener, req->id, 0, e);
        int fd = openat(dir_fd, ".", flags | O_CLOEXEC, (mode & 07777) & ~um);
        e = errno;
        close(dir_fd);
        if (fd < 0) return send_reply(listener, req->id, 0, e);
        return send_addfd(listener, req->id, fd, flags);
    }

    if (target.is_root) {
        if (is_mutation) {
            resolved_close(&target);
            return send_reply(listener, req->id, 0, EISDIR);
        }
        int fd;
        if (is_path_only) {
            fd = target.parent_fd;
            target.parent_fd = -1;
        } else {
            char fdpath[64];
            snprintf(fdpath, sizeof(fdpath), "/proc/self/fd/%d", target.parent_fd);
            fd = open(fdpath, (flags & ~(O_CREAT | O_EXCL | O_NOFOLLOW)) | O_CLOEXEC);
            int e = errno;
            resolved_close(&target);
            if (fd < 0) return send_reply(listener, req->id, 0, e);
            return send_addfd(listener, req->id, fd, flags);
        }
        resolved_close(&target);
        return send_addfd(listener, req->id, fd, flags);
    }

    if (is_mutation && (flags & O_CREAT) && target.rule->kind != RULE_DEV) {
        mode_t um = read_tracee_umask(req->pid);
        int created = openat(target.parent_fd, target.leaf,
                             flags | O_EXCL | O_NOFOLLOW | O_CLOEXEC,
                             (mode & 07777) & ~um);
        if (created >= 0) {
            resolved_close(&target);
            return send_addfd(listener, req->id, created, flags);
        }
        int e = errno;
        if (e != EEXIST || (flags & O_EXCL)) {
            resolved_close(&target);
            return send_reply(listener, req->id, 0, e);
        }
    }

    int pinned = openat(target.parent_fd, target.leaf, O_PATH | O_NOFOLLOW | O_CLOEXEC);
    int pin_err = errno;
    if (pinned < 0) {
        resolved_close(&target);
        return send_reply(listener, req->id, 0, pin_err);
    }

    struct stat st;
    if (fstat(pinned, &st) < 0) {
        int e = errno;
        close(pinned);
        resolved_close(&target);
        return send_reply(listener, req->id, 0, e);
    }

    if (nofollow && S_ISLNK(st.st_mode) && !is_path_only) {
        close(pinned);
        resolved_close(&target);
        return send_reply(listener, req->id, 0, ELOOP);
    }

    if (is_path_only) {
        if ((flags & O_DIRECTORY) && !S_ISDIR(st.st_mode)) {
            close(pinned);
            resolved_close(&target);
            return send_reply(listener, req->id, 0, ENOTDIR);
        }
        resolved_close(&target);
        return send_addfd(listener, req->id, pinned, flags);
    }

    if (is_mutation) {
        if (target.rule->kind == RULE_DEV) {
            if (!S_ISCHR(st.st_mode)) {
                close(pinned);
                resolved_close(&target);
                return send_reply(listener, req->id, 0, EROFS);
            }
        } else if (S_ISREG(st.st_mode) && st.st_nlink != 1) {
            close(pinned);
            resolved_close(&target);
            return send_reply(listener, req->id, 0, EPERM);
        }
    }

    if (S_ISFIFO(st.st_mode) && !(flags & O_NONBLOCK)) {
        struct fifo_open_job *job = malloc(sizeof(*job));
        resolved_close(&target);
        if (!job) {
            close(pinned);
            return send_reply(listener, req->id, 0, ENOMEM);
        }
        job->listener = listener;
        job->id = req->id;
        job->pinned_fd = pinned;
        job->open_flags = flags;
        pthread_t tid;
        pthread_attr_t attr;
        pthread_attr_init(&attr);
        pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
        int prc = pthread_create(&tid, &attr, fifo_open_thread, job);
        pthread_attr_destroy(&attr);
        if (prc != 0) {
            close(pinned);
            free(job);
            return send_reply(listener, req->id, 0, prc);
        }
        return 0;
    }

    char fdpath[64];
    snprintf(fdpath, sizeof(fdpath), "/proc/self/fd/%d", pinned);
    int opened = open(fdpath, (flags & ~(O_CREAT | O_EXCL | O_NOFOLLOW)) | O_CLOEXEC);
    int open_err = errno;
    close(pinned);
    resolved_close(&target);
    if (opened < 0) return send_reply(listener, req->id, 0, open_err);
    return send_addfd(listener, req->id, opened, flags);
}

static int check_writable_rule(const struct mount_rule *rule) {
    if (!rule) return ENOENT;
    if (rule->kind == RULE_TMPFS_DENY) return EACCES;
    if (!rule->writable) return EROFS;
    return 0;
}

static int handle_mkdir(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                        const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                        mode_t mode) {
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            false, true, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err && target.is_root) err = EEXIST;
    if (!err) {
        mode_t um = read_tracee_umask(req->pid);
        if (mkdirat(target.parent_fd, target.leaf, (mode & 07777) & ~um) < 0) err = errno;
    }
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

static int handle_unlink(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                         const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                         int flags) {
    if (flags != 0 && flags != AT_REMOVEDIR) {
        return send_reply(listener, req->id, 0, EINVAL);
    }
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            false, false, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err && (target.is_root || policy_has_protected_descendant(cfg, target.logical))) {
        err = EBUSY;
    }
    if (!err && unlinkat(target.parent_fd, target.leaf, flags) < 0) err = errno;
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

static int handle_rename(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                         const struct seccomp_notif *req, int olddirfd, __u64 old_addr,
                         int newdirfd, __u64 new_addr, unsigned int flags) {
    char old_raw[PATH_MAX], new_raw[PATH_MAX];
    if (!read_tracee_string(req->pid, old_addr, old_raw, sizeof(old_raw)) ||
        !read_tracee_string(req->pid, new_addr, new_raw, sizeof(new_raw))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    struct resolved_target src, dst;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, olddirfd, old_raw, false, false, &src);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    rc = resolve_target(cfg, supervisor_pid, req->pid, newdirfd, new_raw, false, true, &dst);
    if (rc < 0) {
        resolved_close(&src);
        return send_reply(listener, req->id, 0, -rc);
    }

    int err = check_writable_rule(src.rule);
    if (!err) err = check_writable_rule(dst.rule);
    if (!err && (src.is_root || dst.is_root ||
                 policy_has_protected_descendant(cfg, src.logical) ||
                 policy_has_protected_descendant(cfg, dst.logical))) {
        err = EBUSY;
    }
    if (!err) {
        if (flags == 0) {
            if (renameat(src.parent_fd, src.leaf, dst.parent_fd, dst.leaf) < 0) err = errno;
        } else {
#ifdef SYS_renameat2
            if (syscall(SYS_renameat2, src.parent_fd, src.leaf, dst.parent_fd, dst.leaf, flags) < 0) {
                err = errno;
            }
#else
            err = ENOSYS;
#endif
        }
    }
    resolved_close(&dst);
    resolved_close(&src);
    return send_reply(listener, req->id, 0, err);
}

static int handle_symlink(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                          const struct seccomp_notif *req, __u64 target_addr,
                          int newdirfd, __u64 linkpath_addr) {
    char sym_target[PATH_MAX], raw_link[PATH_MAX];
    if (!read_tracee_string(req->pid, target_addr, sym_target, sizeof(sym_target)) ||
        !read_tracee_string(req->pid, linkpath_addr, raw_link, sizeof(raw_link))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    struct resolved_target dst;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, newdirfd, raw_link, false, true, &dst);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(dst.rule);
    if (!err && dst.is_root) err = EEXIST;
    if (!err && symlinkat(sym_target, dst.parent_fd, dst.leaf) < 0) err = errno;
    resolved_close(&dst);
    return send_reply(listener, req->id, 0, err);
}

static int handle_link(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                       const struct seccomp_notif *req, int olddirfd, __u64 old_addr,
                       int newdirfd, __u64 new_addr, int flags) {
    if (flags & AT_EMPTY_PATH) return send_reply(listener, req->id, 0, EPERM);
    char old_raw[PATH_MAX], new_raw[PATH_MAX];
    if (!read_tracee_string(req->pid, old_addr, old_raw, sizeof(old_raw)) ||
        !read_tracee_string(req->pid, new_addr, new_raw, sizeof(new_raw))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    bool follow_old = (flags & AT_SYMLINK_FOLLOW) != 0;
    struct resolved_target src, dst;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, olddirfd, old_raw,
                            follow_old, false, &src);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    rc = resolve_target(cfg, supervisor_pid, req->pid, newdirfd, new_raw,
                        false, true, &dst);
    if (rc < 0) {
        resolved_close(&src);
        return send_reply(listener, req->id, 0, -rc);
    }

    /* Require both source and destination to be writable so RO files cannot be hardlinked. */
    int err = check_writable_rule(src.rule);
    if (!err) err = check_writable_rule(dst.rule);
    if (!err && (src.is_root || dst.is_root)) err = EPERM;
    if (!err && linkat(src.parent_fd, src.leaf, dst.parent_fd, dst.leaf,
                       flags & AT_SYMLINK_FOLLOW) < 0) {
        err = errno;
    }
    resolved_close(&dst);
    resolved_close(&src);
    return send_reply(listener, req->id, 0, err);
}

static int handle_truncate(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                           const struct seccomp_notif *req, __u64 path_addr, off_t length) {
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, AT_FDCWD, raw_path,
                            true, false, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err && target.is_root) err = EISDIR;
    if (!err) {
        int pinned = openat(target.parent_fd, target.leaf, O_PATH | O_NOFOLLOW | O_CLOEXEC);
        if (pinned < 0) {
            err = errno;
        } else {
            struct stat st;
            if (fstat(pinned, &st) < 0) {
                err = errno;
            } else if (!S_ISREG(st.st_mode) || st.st_nlink != 1) {
                err = S_ISDIR(st.st_mode) ? EISDIR : EPERM;
            } else {
                char fdpath[64];
                snprintf(fdpath, sizeof(fdpath), "/proc/self/fd/%d", pinned);
                int fd = open(fdpath, O_WRONLY | O_CLOEXEC);
                if (fd < 0) {
                    err = errno;
                } else {
                    if (ftruncate(fd, length) < 0) err = errno;
                    close(fd);
                }
            }
            close(pinned);
        }
    }
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

static int handle_chmod(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                        const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                        mode_t mode, int flags) {
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    bool follow = !(flags & AT_SYMLINK_NOFOLLOW);
    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            follow, false, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err) {
        if (target.is_root) {
            if (fchmod(target.parent_fd, mode & 07777) < 0) err = errno;
        } else if (fchmodat(target.parent_fd, target.leaf, mode & 07777,
                            flags & AT_SYMLINK_NOFOLLOW) < 0) {
            err = errno;
        }
    }
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

static int handle_chown(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                        const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                        uid_t uid, gid_t gid, int flags) {
    if (flags & AT_EMPTY_PATH) return send_reply(listener, req->id, 0, EPERM);
    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    bool follow = !(flags & AT_SYMLINK_NOFOLLOW);
    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            follow, false, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err) {
        if (target.is_root) {
            if (fchown(target.parent_fd, uid, gid) < 0) err = errno;
        } else if (fchownat(target.parent_fd, target.leaf, uid, gid,
                            flags & AT_SYMLINK_NOFOLLOW) < 0) {
            err = errno;
        }
    }
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

static int handle_utimensat(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                            const struct seccomp_notif *req, int dirfd, __u64 path_addr,
                            __u64 times_addr, int flags) {
    struct timespec times[2];
    const struct timespec *times_ptr = NULL;
    if (times_addr) {
        if (!read_tracee_bytes(req->pid, times_addr, times, sizeof(times))) {
            return send_reply(listener, req->id, 0, EFAULT);
        }
        times_ptr = times;
    }

    if (!path_addr) {
        /* futimens(fd, times) arrives as utimensat(fd, NULL, times, 0). */
        char fd_path[PATH_MAX];
        int rc = get_dirfd_path(req->pid, dirfd, fd_path, sizeof(fd_path));
        if (rc < 0) return send_reply(listener, req->id, 0, -rc);
        if (!notif_valid(listener, req->id)) return 0;
        const struct mount_rule *rule = policy_lookup(cfg, fd_path);
        int err = check_writable_rule(rule);
        if (!err) {
            char proc[64];
            snprintf(proc, sizeof(proc), "/proc/%d/fd/%d", (int)req->pid, dirfd);
            if (utimensat(AT_FDCWD, proc, times_ptr, 0) < 0) err = errno;
        }
        return send_reply(listener, req->id, 0, err);
    }

    char raw_path[PATH_MAX];
    if (!read_tracee_string(req->pid, path_addr, raw_path, sizeof(raw_path))) {
        return send_reply(listener, req->id, 0, EFAULT);
    }
    if (!notif_valid(listener, req->id)) return 0;

    bool follow = !(flags & AT_SYMLINK_NOFOLLOW);
    struct resolved_target target;
    int rc = resolve_target(cfg, supervisor_pid, req->pid, dirfd, raw_path,
                            follow, false, &target);
    if (rc < 0) return send_reply(listener, req->id, 0, -rc);
    int err = check_writable_rule(target.rule);
    if (!err) {
        if (target.is_root) {
            if (utimensat(target.parent_fd, NULL, times_ptr, 0) < 0) err = errno;
        } else if (utimensat(target.parent_fd, target.leaf, times_ptr,
                             flags & AT_SYMLINK_NOFOLLOW) < 0) {
            err = errno;
        }
    }
    resolved_close(&target);
    return send_reply(listener, req->id, 0, err);
}

int fs_handle_notif(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                    const struct seccomp_notif *req) {
    const __u64 *a = req->data.args;
    switch (req->data.nr) {
        case SYS_openat:
            return handle_open(listener, supervisor_pid, cfg, req,
                               (int)a[0], a[1], (int)a[2], (mode_t)a[3]);
#ifdef SYS_open
        case SYS_open:
            return handle_open(listener, supervisor_pid, cfg, req,
                               AT_FDCWD, a[0], (int)a[1], (mode_t)a[2]);
#endif
#ifdef SYS_creat
        case SYS_creat:
            return handle_open(listener, supervisor_pid, cfg, req,
                               AT_FDCWD, a[0], O_CREAT | O_WRONLY | O_TRUNC, (mode_t)a[1]);
#endif
        case SYS_mkdirat:
            return handle_mkdir(listener, supervisor_pid, cfg, req,
                                (int)a[0], a[1], (mode_t)a[2]);
#ifdef SYS_mkdir
        case SYS_mkdir:
            return handle_mkdir(listener, supervisor_pid, cfg, req,
                                AT_FDCWD, a[0], (mode_t)a[1]);
#endif
        case SYS_unlinkat:
            return handle_unlink(listener, supervisor_pid, cfg, req,
                                 (int)a[0], a[1], (int)a[2]);
#ifdef SYS_unlink
        case SYS_unlink:
            return handle_unlink(listener, supervisor_pid, cfg, req,
                                 AT_FDCWD, a[0], 0);
#endif
#ifdef SYS_rmdir
        case SYS_rmdir:
            return handle_unlink(listener, supervisor_pid, cfg, req,
                                 AT_FDCWD, a[0], AT_REMOVEDIR);
#endif
#ifdef SYS_renameat
        case SYS_renameat:
            return handle_rename(listener, supervisor_pid, cfg, req,
                                 (int)a[0], a[1], (int)a[2], a[3], 0);
#endif
#ifdef SYS_renameat2
        case SYS_renameat2:
            return handle_rename(listener, supervisor_pid, cfg, req,
                                 (int)a[0], a[1], (int)a[2], a[3], (unsigned int)a[4]);
#endif
#ifdef SYS_rename
        case SYS_rename:
            return handle_rename(listener, supervisor_pid, cfg, req,
                                 AT_FDCWD, a[0], AT_FDCWD, a[1], 0);
#endif
        case SYS_symlinkat:
            return handle_symlink(listener, supervisor_pid, cfg, req,
                                  a[0], (int)a[1], a[2]);
#ifdef SYS_symlink
        case SYS_symlink:
            return handle_symlink(listener, supervisor_pid, cfg, req,
                                  a[0], AT_FDCWD, a[1]);
#endif
        case SYS_linkat:
            return handle_link(listener, supervisor_pid, cfg, req,
                               (int)a[0], a[1], (int)a[2], a[3], (int)a[4]);
#ifdef SYS_link
        case SYS_link:
            return handle_link(listener, supervisor_pid, cfg, req,
                               AT_FDCWD, a[0], AT_FDCWD, a[1], 0);
#endif
        case SYS_truncate:
            return handle_truncate(listener, supervisor_pid, cfg, req,
                                   a[0], (off_t)a[1]);
        case SYS_fchmodat:
            return handle_chmod(listener, supervisor_pid, cfg, req,
                                (int)a[0], a[1], (mode_t)a[2], (int)a[3]);
#ifdef SYS_chmod
        case SYS_chmod:
            return handle_chmod(listener, supervisor_pid, cfg, req,
                                AT_FDCWD, a[0], (mode_t)a[1], 0);
#endif
        case SYS_fchownat:
            return handle_chown(listener, supervisor_pid, cfg, req,
                                (int)a[0], a[1], (uid_t)a[2], (gid_t)a[3], (int)a[4]);
#ifdef SYS_chown
        case SYS_chown:
            return handle_chown(listener, supervisor_pid, cfg, req,
                                AT_FDCWD, a[0], (uid_t)a[1], (gid_t)a[2], 0);
#endif
#ifdef SYS_lchown
        case SYS_lchown:
            return handle_chown(listener, supervisor_pid, cfg, req,
                                AT_FDCWD, a[0], (uid_t)a[1], (gid_t)a[2], AT_SYMLINK_NOFOLLOW);
#endif
        case SYS_utimensat:
            return handle_utimensat(listener, supervisor_pid, cfg, req,
                                    (int)a[0], a[1], a[2], (int)a[3]);
        default:
            return send_reply(listener, req->id, 0, EPERM);
    }
}
