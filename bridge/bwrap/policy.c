#define _GNU_SOURCE
#include "policy.h"

#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

void policy_init(struct bwrap_config *cfg) {
    memset(cfg, 0, sizeof(*cfg));
}

static void remove_tree(const char *dir) {
    DIR *dp = opendir(dir);
    if (!dp) {
        unlink(dir);
        return;
    }
    struct dirent *ent;
    while ((ent = readdir(dp)) != NULL) {
        if (!strcmp(ent->d_name, ".") || !strcmp(ent->d_name, "..")) continue;
        char child[PATH_MAX];
        if (snprintf(child, sizeof(child), "%s/%s", dir, ent->d_name) >= (int)sizeof(child)) {
            continue;
        }
        struct stat st;
        if (lstat(child, &st) == 0 && S_ISDIR(st.st_mode)) {
            chmod(child, 0700);
            remove_tree(child);
        } else {
            unlink(child);
        }
    }
    closedir(dp);
    rmdir(dir);
}

void policy_cleanup(struct bwrap_config *cfg) {
    if (cfg->temp_root[0]) {
        chmod(cfg->temp_root, 0700);
        remove_tree(cfg->temp_root);
        cfg->temp_root[0] = '\0';
    }
    free(cfg->rules);
    cfg->rules = NULL;
    cfg->rule_count = cfg->rule_cap = 0;
    for (size_t i = 0; i < cfg->env_count; ++i) {
        free(cfg->env_ops[i].key);
        free(cfg->env_ops[i].val);
    }
    free(cfg->env_ops);
    cfg->env_ops = NULL;
    cfg->env_count = cfg->env_cap = 0;
}

bool policy_normalize_path(const char *in, char *out, size_t cap) {
    if (!in || in[0] != '/' || cap < 2) return false;
    char *parts[256];
    size_t part_lens[256];
    size_t depth = 0;

    const char *p = in;
    while (*p) {
        while (*p == '/') p++;
        if (!*p) break;
        const char *start = p;
        while (*p && *p != '/') p++;
        size_t len = (size_t)(p - start);
        if (len == 1 && start[0] == '.') {
            continue;
        } else if (len == 2 && start[0] == '.' && start[1] == '.') {
            if (depth > 0) depth--;
        } else {
            if (depth >= 256) return false;
            parts[depth] = (char *)start;
            part_lens[depth] = len;
            depth++;
        }
    }

    if (depth == 0) {
        out[0] = '/';
        out[1] = '\0';
        return true;
    }

    size_t pos = 0;
    for (size_t i = 0; i < depth; ++i) {
        if (pos + 1 + part_lens[i] >= cap) return false;
        out[pos++] = '/';
        memcpy(out + pos, parts[i], part_lens[i]);
        pos += part_lens[i];
    }
    out[pos] = '\0';
    return true;
}

bool policy_canonicalize_existing_prefix(const char *in, char *out, size_t cap) {
    char norm[PATH_MAX];
    if (!policy_normalize_path(in, norm, sizeof(norm))) return false;

    char probe[PATH_MAX];
    snprintf(probe, sizeof(probe), "%s", norm);

    char resolved[PATH_MAX];
    char tail[PATH_MAX];
    tail[0] = '\0';

    while (true) {
        if (realpath(probe, resolved) != NULL) {
            if (tail[0] == '\0') {
                return policy_normalize_path(resolved, out, cap);
            }
            char combined[PATH_MAX];
            if (strcmp(resolved, "/") == 0) {
                if (snprintf(combined, sizeof(combined), "/%s", tail) >= (int)sizeof(combined)) {
                    return false;
                }
            } else {
                if (snprintf(combined, sizeof(combined), "%s/%s", resolved, tail) >=
                    (int)sizeof(combined)) {
                    return false;
                }
            }
            return policy_normalize_path(combined, out, cap);
        }
        if (strcmp(probe, "/") == 0) {
            return policy_normalize_path(norm, out, cap);
        }
        char *slash = strrchr(probe, '/');
        if (!slash) return policy_normalize_path(norm, out, cap);
        char next_tail[PATH_MAX];
        if (tail[0] == '\0') {
            if (snprintf(next_tail, sizeof(next_tail), "%s", slash + 1) >= (int)sizeof(next_tail)) {
                return false;
            }
        } else {
            if (snprintf(next_tail, sizeof(next_tail), "%s/%s", slash + 1, tail) >=
                (int)sizeof(next_tail)) {
                return false;
            }
        }
        snprintf(tail, sizeof(tail), "%s", next_tail);
        if (slash == probe) {
            probe[1] = '\0';
        } else {
            *slash = '\0';
        }
    }
}

static bool path_is_prefix(const char *path, const char *prefix, size_t prefix_len) {
    if (prefix_len == 1 && prefix[0] == '/') return path[0] == '/';
    if (strncmp(path, prefix, prefix_len) != 0) return false;
    return path[prefix_len] == '\0' || path[prefix_len] == '/';
}

static int ensure_temp_root(struct bwrap_config *cfg) {
    if (cfg->temp_root[0]) return 0;
    const char *tmp = getenv("TMPDIR");
    if (!tmp || !tmp[0]) tmp = "/tmp";
    char base[PATH_MAX];
    if (!policy_canonicalize_existing_prefix(tmp, base, sizeof(base))) {
        snprintf(base, sizeof(base), "%s", tmp);
    }
    char tmpl[PATH_MAX];
    if (snprintf(tmpl, sizeof(tmpl), "%s/naron-bwrap-XXXXXX", base) >= (int)sizeof(tmpl)) {
        return -1;
    }
    if (!mkdtemp(tmpl)) return -1;
    snprintf(cfg->temp_root, sizeof(cfg->temp_root), "%s", tmpl);
    return 0;
}

static int make_temp_backing_dir(struct bwrap_config *cfg, char *out, size_t cap) {
    if (ensure_temp_root(cfg) < 0) return -1;
    if (snprintf(out, cap, "%s/d%u", cfg->temp_root, cfg->temp_seq++) >= (int)cap) return -1;
    if (mkdir(out, 0700) < 0) return -1;
    return 0;
}

static int copy_fd_to_temp_file(struct bwrap_config *cfg, int fd, mode_t perms,
                                char *out, size_t cap) {
    if (ensure_temp_root(cfg) < 0) return -1;
    if (snprintf(out, cap, "%s/f%u", cfg->temp_root, cfg->temp_seq++) >= (int)cap) return -1;
    int out_fd = open(out, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, perms ? (perms & 0777) : 0600);
    if (out_fd < 0) return -1;
    char buf[8192];
    ssize_t n;
    while ((n = read(fd, buf, sizeof(buf))) > 0) {
        ssize_t off = 0;
        while (off < n) {
            ssize_t w = write(out_fd, buf + off, (size_t)(n - off));
            if (w < 0) {
                if (errno == EINTR) continue;
                close(out_fd);
                unlink(out);
                return -1;
            }
            off += w;
        }
    }
    close(out_fd);
    if (n < 0) {
        unlink(out);
        return -1;
    }
    return 0;
}

static int add_rule(struct bwrap_config *cfg, enum rule_kind kind,
                    const char *dst_in, const char *src_in, bool writable) {
    char dst[PATH_MAX];
    if (!policy_canonicalize_existing_prefix(dst_in, dst, sizeof(dst))) return -1;
    size_t dst_len = strlen(dst);

    char src[PATH_MAX];
    src[0] = '\0';
    if (src_in && src_in[0]) {
        if (!policy_canonicalize_existing_prefix(src_in, src, sizeof(src))) return -1;
    }

    /* Mounting at dst supersedes earlier mounts at dst or strictly inside dst. */
    for (size_t i = 0; i < cfg->rule_count; ++i) {
        if (cfg->rules[i].active && path_is_prefix(cfg->rules[i].dst, dst, dst_len)) {
            cfg->rules[i].active = false;
        }
    }

    if (cfg->rule_count == cfg->rule_cap) {
        size_t next = cfg->rule_cap ? cfg->rule_cap * 2 : 32;
        struct mount_rule *grown = realloc(cfg->rules, next * sizeof(*grown));
        if (!grown) return -1;
        cfg->rules = grown;
        cfg->rule_cap = next;
    }

    struct mount_rule *r = &cfg->rules[cfg->rule_count++];
    memset(r, 0, sizeof(*r));
    r->kind = kind;
    snprintf(r->dst, sizeof(r->dst), "%s", dst);
    r->dst_len = dst_len;
    snprintf(r->src, sizeof(r->src), "%s", src);
    r->src_len = strlen(src);
    r->writable = writable;
    r->active = true;
    return 0;
}

static void remount_ro(struct bwrap_config *cfg, const char *dst_in) {
    char dst[PATH_MAX];
    if (!policy_canonicalize_existing_prefix(dst_in, dst, sizeof(dst))) return;
    for (size_t i = cfg->rule_count; i > 0; --i) {
        struct mount_rule *r = &cfg->rules[i - 1];
        if (!r->active || strcmp(r->dst, dst) != 0) continue;
        r->writable = false;
        if (r->kind == RULE_RW_BIND) r->kind = RULE_RO_BIND;
        else if (r->kind == RULE_TMPFS_RW) r->kind = RULE_TMPFS_RO;
        return;
    }
    /* No exact rule matched: record a read-only overlay on this path. */
    add_rule(cfg, RULE_RO_BIND, dst, dst, false);
}

static int add_env_op(struct bwrap_config *cfg, enum env_op_kind kind,
                      const char *key, const char *val) {
    if (cfg->env_count == cfg->env_cap) {
        size_t next = cfg->env_cap ? cfg->env_cap * 2 : 16;
        struct env_op *grown = realloc(cfg->env_ops, next * sizeof(*grown));
        if (!grown) return -1;
        cfg->env_ops = grown;
        cfg->env_cap = next;
    }
    struct env_op *op = &cfg->env_ops[cfg->env_count++];
    op->kind = kind;
    op->key = strdup(key);
    op->val = val ? strdup(val) : NULL;
    if (!op->key || (val && !op->val)) return -1;
    return 0;
}

static bool parse_int(const char *s, int *out) {
    if (!s || !*s) return false;
    char *end = NULL;
    long v = strtol(s, &end, 10);
    if (!end || *end != '\0' || v < 0 || v > 1000000) return false;
    *out = (int)v;
    return true;
}

static bool parse_octal(const char *s, mode_t *out) {
    if (!s || !*s) return false;
    char *end = NULL;
    unsigned long v = strtoul(s, &end, 8);
    if (!end || *end != '\0' || v > 07777) return false;
    *out = (mode_t)v;
    return true;
}

static bool fd_to_path(int fd, char *out, size_t cap) {
    char proc[64];
    snprintf(proc, sizeof(proc), "/proc/self/fd/%d", fd);
    ssize_t len = readlink(proc, out, cap - 1);
    if (len <= 0 || (size_t)len >= cap) return false;
    out[len] = '\0';
    return out[0] == '/';
}

int policy_parse_args(struct bwrap_config *cfg, int argc, char **argv) {
    bool has_perms = false;
    mode_t pending_perms = 0755;
    bool unshare_all = false;
    bool share_net = false;

    int i = 1;
    while (i < argc) {
        const char *arg = argv[i];
        if (strcmp(arg, "--") == 0) {
            i++;
            break;
        }
        if (arg[0] != '-') {
            break;
        }

        if (strcmp(arg, "--help") == 0) {
            cfg->show_help = true;
            return 0;
        } else if (strcmp(arg, "--version") == 0) {
            cfg->show_version = true;
            return 0;
        } else if (strcmp(arg, "--unshare-all") == 0) {
            unshare_all = true;
            i++;
        } else if (strcmp(arg, "--share-net") == 0) {
            share_net = true;
            i++;
        } else if (strcmp(arg, "--naron-codex-home") == 0) {
            if (i + 1 >= argc || argv[i + 1][0] != '/') return -1;
            cfg->codex_home = argv[i + 1];
            i += 2;
        } else if (strcmp(arg, "--unshare-net") == 0) {
            cfg->unshare_net = true;
            i++;
        } else if (strcmp(arg, "--unshare-user") == 0 ||
                   strcmp(arg, "--unshare-user-try") == 0 ||
                   strcmp(arg, "--unshare-pid") == 0 ||
                   strcmp(arg, "--unshare-ipc") == 0 ||
                   strcmp(arg, "--unshare-uts") == 0 ||
                   strcmp(arg, "--unshare-cgroup") == 0 ||
                   strcmp(arg, "--unshare-cgroup-try") == 0 ||
                   strcmp(arg, "--disable-userns") == 0 ||
                   strcmp(arg, "--assert-userns-disabled") == 0 ||
                   strcmp(arg, "--as-pid-1") == 0 ||
                   strcmp(arg, "--level-prefix") == 0 ||
                   strcmp(arg, "--not-a-security-boundary") == 0) {
            i++;
        } else if (strcmp(arg, "--die-with-parent") == 0) {
            cfg->die_with_parent = true;
            i++;
        } else if (strcmp(arg, "--new-session") == 0) {
            cfg->new_session = true;
            i++;
        } else if (strcmp(arg, "--clearenv") == 0) {
            cfg->clearenv = true;
            i++;
        } else if (strcmp(arg, "--cap-drop") == 0) {
            if (i + 1 >= argc) return -1;
            if (strcasecmp(argv[i + 1], "ALL") == 0) cfg->cap_drop_all = true;
            i += 2;
        } else if (strcmp(arg, "--cap-add") == 0 ||
                   strcmp(arg, "--uid") == 0 ||
                   strcmp(arg, "--gid") == 0 ||
                   strcmp(arg, "--hostname") == 0 ||
                   strcmp(arg, "--size") == 0 ||
                   strcmp(arg, "--proc") == 0 ||
                   strcmp(arg, "--mqueue") == 0 ||
                   strcmp(arg, "--exec-label") == 0 ||
                   strcmp(arg, "--file-label") == 0 ||
                   strcmp(arg, "--lock-file") == 0 ||
                   strcmp(arg, "--sync-fd") == 0 ||
                   strcmp(arg, "--info-fd") == 0 ||
                   strcmp(arg, "--json-status-fd") == 0 ||
                   strcmp(arg, "--block-fd") == 0 ||
                   strcmp(arg, "--userns-block-fd") == 0 ||
                   strcmp(arg, "--userns") == 0 ||
                   strcmp(arg, "--userns2") == 0 ||
                   strcmp(arg, "--pidns") == 0 ||
                   strcmp(arg, "--seccomp") == 0 ||
                   strcmp(arg, "--add-seccomp-fd") == 0) {
            if (i + 1 >= argc) return -1;
            i += 2;
        } else if (strcmp(arg, "--argv0") == 0) {
            if (i + 1 >= argc) return -1;
            cfg->argv0 = argv[i + 1];
            i += 2;
        } else if (strcmp(arg, "--chdir") == 0) {
            if (i + 1 >= argc) return -1;
            cfg->chdir_path = argv[i + 1];
            i += 2;
        } else if (strcmp(arg, "--setenv") == 0) {
            if (i + 2 >= argc) return -1;
            if (add_env_op(cfg, ENV_SET, argv[i + 1], argv[i + 2]) < 0) return -1;
            i += 3;
        } else if (strcmp(arg, "--unsetenv") == 0) {
            if (i + 1 >= argc) return -1;
            if (add_env_op(cfg, ENV_UNSET, argv[i + 1], NULL) < 0) return -1;
            i += 2;
        } else if (strcmp(arg, "--perms") == 0) {
            if (i + 1 >= argc || !parse_octal(argv[i + 1], &pending_perms)) return -1;
            has_perms = true;
            i += 2;
        } else if (strcmp(arg, "--dev") == 0) {
            if (i + 1 >= argc) return -1;
            if (add_rule(cfg, RULE_DEV, argv[i + 1], "/dev", false) < 0) return -1;
            has_perms = false;
            i += 2;
        } else if (strcmp(arg, "--ro-bind") == 0 || strcmp(arg, "--ro-bind-try") == 0) {
            if (i + 2 >= argc) return -1;
            bool is_try = strcmp(arg, "--ro-bind-try") == 0;
            struct stat st;
            if (lstat(argv[i + 1], &st) == 0 || !is_try) {
                if (add_rule(cfg, RULE_RO_BIND, argv[i + 2], argv[i + 1], false) < 0) return -1;
            }
            has_perms = false;
            i += 3;
        } else if (strcmp(arg, "--bind") == 0 || strcmp(arg, "--bind-try") == 0 ||
                   strcmp(arg, "--dev-bind") == 0 || strcmp(arg, "--dev-bind-try") == 0) {
            if (i + 2 >= argc) return -1;
            bool is_try = strstr(arg, "-try") != NULL;
            struct stat st;
            if (lstat(argv[i + 1], &st) == 0 || !is_try) {
                if (add_rule(cfg, RULE_RW_BIND, argv[i + 2], argv[i + 1], true) < 0) return -1;
            }
            has_perms = false;
            i += 3;
        } else if (strcmp(arg, "--bind-fd") == 0 || strcmp(arg, "--ro-bind-fd") == 0) {
            if (i + 2 >= argc) return -1;
            int fd = -1;
            char src_path[PATH_MAX];
            if (!parse_int(argv[i + 1], &fd) || !fd_to_path(fd, src_path, sizeof(src_path))) {
                return -1;
            }
            bool writable = strcmp(arg, "--bind-fd") == 0;
            enum rule_kind kind = writable ? RULE_RW_BIND : RULE_RO_BIND;
            if (add_rule(cfg, kind, argv[i + 2], src_path, writable) < 0) return -1;
            has_perms = false;
            i += 3;
        } else if (strcmp(arg, "--tmpfs") == 0) {
            if (i + 1 >= argc) return -1;
            if (has_perms && pending_perms == 0) {
                if (add_rule(cfg, RULE_TMPFS_DENY, argv[i + 1], NULL, false) < 0) return -1;
            } else {
                char backing[PATH_MAX];
                if (make_temp_backing_dir(cfg, backing, sizeof(backing)) < 0) return -1;
                if (add_rule(cfg, RULE_TMPFS_RW, argv[i + 1], backing, true) < 0) return -1;
            }
            has_perms = false;
            i += 2;
        } else if (strcmp(arg, "--remount-ro") == 0) {
            if (i + 1 >= argc) return -1;
            remount_ro(cfg, argv[i + 1]);
            has_perms = false;
            i += 2;
        } else if (strcmp(arg, "--dir") == 0) {
            if (i + 1 >= argc) return -1;
            has_perms = false;
            i += 2;
        } else if (strcmp(arg, "--symlink") == 0 || strcmp(arg, "--chmod") == 0) {
            if (i + 2 >= argc) return -1;
            has_perms = false;
            i += 3;
        } else if (strcmp(arg, "--file") == 0 || strcmp(arg, "--bind-data") == 0 ||
                   strcmp(arg, "--ro-bind-data") == 0) {
            if (i + 2 >= argc) return -1;
            int fd = -1;
            if (!parse_int(argv[i + 1], &fd)) return -1;
            char backing[PATH_MAX];
            mode_t perms = has_perms ? pending_perms : 0600;
            if (copy_fd_to_temp_file(cfg, fd, perms, backing, sizeof(backing)) < 0) return -1;
            bool writable = strcmp(arg, "--ro-bind-data") != 0;
            if (add_rule(cfg, RULE_FILE, argv[i + 2], backing, writable) < 0) return -1;
            has_perms = false;
            i += 3;
        } else {
            fprintf(stderr, "bwrap: Unknown option %s\n", arg);
            return -1;
        }
    }

    if (unshare_all && !share_net) {
        cfg->unshare_net = true;
    }

    if (i >= argc) {
        fprintf(stderr, "bwrap: No command specified\n");
        return -1;
    }

    /* Default root to read-only if no rule covered "/". */
    if (!policy_lookup(cfg, "/")) {
        if (add_rule(cfg, RULE_RO_BIND, "/", "/", false) < 0) return -1;
    }

    /* Keep this rule last. Only Codex itself can write its session state. */
    if (cfg->codex_home) {
        if (cfg->unshare_net ||
            add_rule(cfg, RULE_RO_BIND, cfg->codex_home, cfg->codex_home, false) < 0 ||
            !strcmp(cfg->rules[cfg->rule_count - 1].dst, "/")) return -1;
    }
    cfg->cmd_argc = argc - i;
    cfg->cmd_argv = &argv[i];
    return 0;
}

const struct mount_rule *policy_lookup(const struct bwrap_config *cfg, const char *path) {
    const struct mount_rule *best = NULL;
    for (size_t i = 0; i < cfg->rule_count; ++i) {
        const struct mount_rule *r = &cfg->rules[i];
        if (!r->active) continue;
        if (!path_is_prefix(path, r->dst, r->dst_len)) continue;
        if (!best || r->dst_len >= best->dst_len) {
            best = r;
        }
    }
    return best;
}

bool policy_has_protected_descendant(const struct bwrap_config *cfg, const char *dir_path) {
    size_t len = strlen(dir_path);
    for (size_t i = 0; i < cfg->rule_count; ++i) {
        const struct mount_rule *r = &cfg->rules[i];
        if (!r->active || r->writable) continue;
        if (r->dst_len <= len) continue;
        if (path_is_prefix(r->dst, dir_path, len)) return true;
    }
    return false;
}

bool policy_map_to_host(const struct mount_rule *rule, const char *logical,
                        char *out, size_t cap) {
    if (!rule || !rule->src[0]) return false;
    const char *suffix = logical + rule->dst_len;
    if (rule->dst_len == 1 && rule->dst[0] == '/') {
        suffix = logical;
    }
    while (*suffix == '/') suffix++;
    if (!*suffix) {
        return snprintf(out, cap, "%s", rule->src) < (int)cap;
    }
    if (rule->src_len == 1 && rule->src[0] == '/') {
        return snprintf(out, cap, "/%s", suffix) < (int)cap;
    }
    return snprintf(out, cap, "%s/%s", rule->src, suffix) < (int)cap;
}

bool policy_is_safe_dev_write(const char *logical) {
    if (!strcmp(logical, "/dev/null") ||
        !strcmp(logical, "/dev/zero") ||
        !strcmp(logical, "/dev/full") ||
        !strcmp(logical, "/dev/random") ||
        !strcmp(logical, "/dev/urandom") ||
        !strcmp(logical, "/dev/tty") ||
        !strcmp(logical, "/dev/ptmx")) {
        return true;
    }
    if (strncmp(logical, "/dev/pts/", 9) == 0 && logical[9] != '\0') {
        for (const char *p = logical + 9; *p; ++p) {
            if (!isdigit((unsigned char)*p)) return false;
        }
        return true;
    }
    return false;
}

void policy_print_help(const char *prog) {
    printf(
        "usage: %s [OPTIONS...] [--] COMMAND [ARGS...]\n\n"
        "    --help                       Print this help\n"
        "    --version                    Print version\n"
        "    --argv0 VALUE                Set argv[0] to VALUE\n"
        "    --unshare-all                Unshare all supported namespaces\n"
        "    --share-net                  Retain network access\n"
        "    --unshare-user               Isolate user namespace (seccomp mode)\n"
        "    --unshare-user-try           Isolate user namespace if supported\n"
        "    --unshare-ipc                Isolate IPC namespace\n"
        "    --unshare-pid                Isolate PID namespace\n"
        "    --unshare-net                Disable network access\n"
        "    --unshare-uts                Isolate UTS namespace\n"
        "    --chdir DIR                  Change directory to DIR\n"
        "    --clearenv                   Unset all environment variables\n"
        "    --setenv VAR VALUE           Set an environment variable\n"
        "    --unsetenv VAR               Unset an environment variable\n"
        "    --bind SRC DEST              Bind mount host path SRC on DEST\n"
        "    --bind-try SRC DEST          Bind mount SRC on DEST if it exists\n"
        "    --dev-bind SRC DEST          Bind mount SRC on DEST with devices\n"
        "    --dev-bind-try SRC DEST      Dev-bind SRC on DEST if it exists\n"
        "    --ro-bind SRC DEST           Bind mount host path SRC readonly on DEST\n"
        "    --ro-bind-try SRC DEST       Readonly bind SRC on DEST if it exists\n"
        "    --bind-fd FD DEST            Bind open directory/path fd on DEST\n"
        "    --ro-bind-fd FD DEST         Readonly bind open fd on DEST\n"
        "    --remount-ro DEST            Remount DEST as readonly\n"
        "    --proc DEST                  Mount procfs on DEST\n"
        "    --dev DEST                   Mount dev on DEST\n"
        "    --tmpfs DEST                 Mount tmpfs on DEST\n"
        "    --dir DEST                   Create dir at DEST\n"
        "    --file FD DEST               Copy from FD to DEST\n"
        "    --bind-data FD DEST          Copy from FD to file at DEST\n"
        "    --ro-bind-data FD DEST       Copy from FD to readonly file at DEST\n"
        "    --symlink SRC DEST           Create symlink at DEST\n"
        "    --new-session                Create a new terminal session\n"
        "    --die-with-parent            Kill child when parent dies\n"
        "    --as-pid-1                   Do not install a PID 1 reaper\n"
        "    --cap-drop CAP               Drop capability\n"
        "    --perms OCTAL                Set permissions of next argument\n"
        "    --size BYTES                 Set size of next tmpfs\n",
        prog ? prog : "bwrap");
}

void policy_print_version(void) {
    puts("bubblewrap 0.11.0 (naron-seccomp)");
}
