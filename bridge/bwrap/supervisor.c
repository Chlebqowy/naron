#define _GNU_SOURCE
#include "supervisor.h"
#include "fs.h"

#include <errno.h>
#include <fcntl.h>
#include <linux/seccomp.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

static volatile sig_atomic_t g_forward_sig = 0;

static void on_forward_signal(int sig) {
    g_forward_sig = sig;
}

/* Only the original CLI thread group may use its network and write its state.
 * Children inherit the filter, including grandchildren that start new sessions. */
static int handle_codex_notif(int listener, pid_t supervisor, pid_t cli,
                              const struct bwrap_config *cfg, const struct seccomp_notif *req) {
    char task[80];
    snprintf(task, sizeof(task), "/proc/%d/task/%u", (int)cli, req->pid);
    bool is_cli = cli > 0 && access(task, F_OK) == 0;
    bool allow = is_cli;
    switch (req->data.nr) {
        /* ADDFD rejects O_PATH descriptors. For native Codex the mounts are
         * identity mappings and O_PATH grants no data access or mutation. */
        case SYS_openat:
            if (!(req->data.args[2] & O_PATH)) goto filesystem;
            allow = true;
            break;
#ifdef SYS_open
        case SYS_open:
            if (!(req->data.args[1] & O_PATH)) goto filesystem;
            allow = true;
            break;
#endif
        case SYS_socketpair:
            if (req->data.args[0] == AF_UNIX) allow = true;
            /* fall through */
        case SYS_socket:
        case SYS_connect:
        case SYS_bind:
        case SYS_listen:
        case SYS_accept:
        case SYS_accept4:
            break;
        default:
        filesystem:
            /* Notifications are handled serially in the supervisor. */
            cfg->rules[cfg->rule_count - 1].writable = is_cli;
            return fs_handle_notif(listener, supervisor, cfg, req);
    }
    struct seccomp_notif_resp resp = {
        .id = req->id,
        .error = allow ? 0 : -EPERM,
        .flags = allow ? SECCOMP_USER_NOTIF_FLAG_CONTINUE : 0,
    };
    if (ioctl(listener, SECCOMP_IOCTL_NOTIF_SEND, &resp) < 0 &&
        errno != ENOENT && errno != EINTR) return -1;
    return 0;
}

int supervisor_run(int listener, pid_t child_pid, const struct bwrap_config *cfg) {
    signal(SIGPIPE, SIG_IGN);

    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_forward_signal;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGHUP, &sa, NULL);

    pid_t self_pid = getpid();
    bool child_exited = false;
    int child_status = 0;

    while (true) {
        int sig = g_forward_sig;
        if (sig) {
            g_forward_sig = 0;
            if (!child_exited) {
                if (cfg->new_session) {
                    kill(-child_pid, sig);
                } else {
                    kill(child_pid, sig);
                }
            }
        }

        if (!child_exited) {
            pid_t w = waitpid(child_pid, &child_status, WNOHANG);
            if (w == child_pid) {
                child_exited = true;
                if (cfg->new_session) {
                    /* Match bwrap PID namespace teardown when PID 1 exits. */
                    kill(-child_pid, SIGKILL);
                }
            }
        }

        struct pollfd pfd = {
            .fd = listener,
            .events = POLLIN,
            .revents = 0,
        };
        int ready = poll(&pfd, 1, 50);
        if (ready < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (ready == 0) {
            if (child_exited) break;
            continue;
        }

        if (pfd.revents & POLLIN) {
            struct seccomp_notif req;
            memset(&req, 0, sizeof(req));
            if (ioctl(listener, SECCOMP_IOCTL_NOTIF_RECV, &req) < 0) {
                if (errno == EINTR || errno == ENOENT) continue;
                break;
            }
            int rc = cfg->codex_home
                ? handle_codex_notif(listener, self_pid, child_exited ? 0 : child_pid, cfg, &req)
                : fs_handle_notif(listener, self_pid, cfg, &req);
            if (rc < 0) break;
        }

        if (pfd.revents & (POLLHUP | POLLERR | POLLNVAL)) {
            break;
        }
    }

    if (!child_exited) {
        while (waitpid(child_pid, &child_status, 0) < 0) {
            if (errno != EINTR) {
                return 1;
            }
        }
    }

    if (WIFEXITED(child_status)) {
        return WEXITSTATUS(child_status);
    }
    if (WIFSIGNALED(child_status)) {
        return 128 + WTERMSIG(child_status);
    }
    return 1;
}
