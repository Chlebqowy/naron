#define _GNU_SOURCE
#include "policy.h"
#include "seccomp.h"
#include "supervisor.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

static int send_fd(int sock, int fd) {
    union {
        struct cmsghdr align;
        char buf[CMSG_SPACE(sizeof(int))];
    } control;
    memset(&control, 0, sizeof(control));
    char byte = 'R';
    struct iovec iov = {&byte, 1};
    struct msghdr msg = {
        .msg_iov = &iov,
        .msg_iovlen = 1,
        .msg_control = control.buf,
        .msg_controllen = sizeof(control.buf),
    };
    struct cmsghdr *cmsg = CMSG_FIRSTHDR(&msg);
    cmsg->cmsg_level = SOL_SOCKET;
    cmsg->cmsg_type = SCM_RIGHTS;
    cmsg->cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(cmsg), &fd, sizeof(int));
    return sendmsg(sock, &msg, 0) == 1 ? 0 : -1;
}

static int recv_fd(int sock) {
    union {
        struct cmsghdr align;
        char buf[CMSG_SPACE(sizeof(int))];
    } control;
    memset(&control, 0, sizeof(control));
    char byte = 0;
    struct iovec iov = {&byte, 1};
    struct msghdr msg = {
        .msg_iov = &iov,
        .msg_iovlen = 1,
        .msg_control = control.buf,
        .msg_controllen = sizeof(control.buf),
    };
    if (recvmsg(sock, &msg, MSG_CMSG_CLOEXEC) != 1) return -1;
    struct cmsghdr *cmsg = CMSG_FIRSTHDR(&msg);
    if (!cmsg || cmsg->cmsg_level != SOL_SOCKET || cmsg->cmsg_type != SCM_RIGHTS ||
        cmsg->cmsg_len != CMSG_LEN(sizeof(int))) {
        return -1;
    }
    int fd = -1;
    memcpy(&fd, CMSG_DATA(cmsg), sizeof(int));
    return fd;
}

static void apply_env(const struct bwrap_config *cfg) {
    if (cfg->clearenv) {
        if (environ) environ[0] = NULL;
    }
    for (size_t i = 0; i < cfg->env_count; ++i) {
        const struct env_op *op = &cfg->env_ops[i];
        if (op->kind == ENV_SET) {
            setenv(op->key, op->val ? op->val : "", 1);
        } else {
            unsetenv(op->key);
        }
    }
}

static const char *resolve_exec_target(const char *cmd, char *buf, size_t cap) {
    /* On Android/Termux, /usr/bin/true and /bin/true may be absent during preflight probes. */
    if ((strcmp(cmd, "/usr/bin/true") == 0 || strcmp(cmd, "/bin/true") == 0) &&
        access(cmd, X_OK) != 0) {
        const char *prefix = getenv("PREFIX");
        if (prefix && prefix[0]) {
            if (snprintf(buf, cap, "%s/bin/true", prefix) < (int)cap && access(buf, X_OK) == 0) {
                return buf;
            }
        }
        if (access("/system/bin/true", X_OK) == 0) {
            return "/system/bin/true";
        }
    }
    return cmd;
}

static void run_child(int sock, const struct bwrap_config *cfg) {
    if (cfg->die_with_parent) {
        prctl(PR_SET_PDEATHSIG, SIGKILL);
    }
    if (cfg->new_session) {
        setsid();
    }
    if (cfg->chdir_path && chdir(cfg->chdir_path) < 0) {
        fprintf(stderr, "bwrap: chdir %s: %s\n", cfg->chdir_path, strerror(errno));
        _exit(1);
    }

    char fallback_cmd[PATH_MAX];
    const char *exec_path = resolve_exec_target(cfg->cmd_argv[0], fallback_cmd, sizeof(fallback_cmd));

    apply_env(cfg);

    if (cfg->unshare_net) {
        if (seccomp_install_network_filter() < 0) {
            fprintf(stderr, "bwrap: seccomp network filter failed: %s\n", strerror(errno));
            _exit(1);
        }
    }

    int listener = seccomp_install_fs_listener(cfg->codex_home != NULL);
    if (listener < 0) {
        fprintf(stderr, "bwrap: seccomp notification listener unavailable: %s\n", strerror(errno));
        _exit(1);
    }

    if (send_fd(sock, listener) < 0) {
        fprintf(stderr, "bwrap: failed to send seccomp listener: %s\n", strerror(errno));
        _exit(1);
    }
    close(listener);

    /* Wait for parent to confirm it owns the listener before execing. */
    char ack = 0;
    if (read(sock, &ack, 1) != 1) {
        _exit(1);
    }
    close(sock);

    char **argv = calloc((size_t)cfg->cmd_argc + 1, sizeof(char *));
    if (!argv) _exit(1);
    argv[0] = (char *)(cfg->argv0 ? cfg->argv0 : cfg->cmd_argv[0]);
    for (int i = 1; i < cfg->cmd_argc; ++i) {
        argv[i] = cfg->cmd_argv[i];
    }
    argv[cfg->cmd_argc] = NULL;

    if (strchr(exec_path, '/')) {
        execv(exec_path, argv);
    } else {
        /* Resolve via PATH without losing custom argv[0]. */
        const char *path_env = getenv("PATH");
        if (!path_env || !path_env[0]) path_env = "/usr/bin:/bin";
        char *copy = strdup(path_env);
        if (copy) {
            char *saveptr = NULL;
            for (char *dir = strtok_r(copy, ":", &saveptr); dir; dir = strtok_r(NULL, ":", &saveptr)) {
                char candidate[PATH_MAX];
                if (snprintf(candidate, sizeof(candidate), "%s/%s", dir, exec_path) <
                    (int)sizeof(candidate)) {
                    execv(candidate, argv);
                }
            }
            free(copy);
        }
    }

    fprintf(stderr, "bwrap: execvp %s: %s\n", exec_path, strerror(errno));
    _exit(errno == ENOENT ? 127 : 126);
}

int main(int argc, char **argv) {
    struct bwrap_config cfg;
    policy_init(&cfg);

    if (policy_parse_args(&cfg, argc, argv) < 0) {
        policy_cleanup(&cfg);
        return 1;
    }
    if (cfg.show_help) {
        policy_print_help(argv[0]);
        policy_cleanup(&cfg);
        return 0;
    }
    if (cfg.show_version) {
        policy_print_version();
        policy_cleanup(&cfg);
        return 0;
    }

    if (cfg.die_with_parent) {
        prctl(PR_SET_PDEATHSIG, SIGKILL);
    }

    int channel[2];
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, channel) < 0) {
        perror("bwrap: socketpair");
        policy_cleanup(&cfg);
        return 1;
    }

    pid_t child = fork();
    if (child < 0) {
        perror("bwrap: fork");
        close(channel[0]);
        close(channel[1]);
        policy_cleanup(&cfg);
        return 1;
    }

    if (child == 0) {
        close(channel[0]);
        run_child(channel[1], &cfg);
        _exit(1);
    }

    close(channel[1]);
    int listener = recv_fd(channel[0]);
    if (listener < 0) {
        close(channel[0]);
        int status = 0;
        waitpid(child, &status, 0);
        policy_cleanup(&cfg);
        return WIFEXITED(status) ? WEXITSTATUS(status) : 1;
    }

    char ack = 'G';
    if (write(channel[0], &ack, 1) != 1) {
        close(channel[0]);
        close(listener);
        kill(child, SIGKILL);
        waitpid(child, NULL, 0);
        policy_cleanup(&cfg);
        return 1;
    }
    close(channel[0]);

    int exit_code = supervisor_run(listener, child, &cfg);
    close(listener);
    policy_cleanup(&cfg);
    return exit_code;
}
