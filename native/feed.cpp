// The television's frame-fed media player (the one its own browser plays DASH
// through), behind plain C calls the Rust side makes. Built as a small library
// of its own and loaded at run time: where it is missing or does not fit the
// television, the app still starts and plays the other way.
#include <StarfishMediaAPIs.h>
#include <cstdio>
#include <cstring>
#include <new>
#include <string>

extern "C" {

typedef void (*nf_event)(int type, int64_t num, const char *text, void *who);

// Nothing thrown inside the television's library may travel into Rust.
#define GUARD(call) \
    try { return (call) ? 1 : 0; } catch (...) { return 0; }

static StarfishMediaAPIs *of(void *h) { return static_cast<StarfishMediaAPIs *>(h); }

void *nf_open(const char *app) {
    try { return new (std::nothrow) StarfishMediaAPIs(app); } catch (...) { return nullptr; }
}

int nf_load(void *h, const char *payload, nf_event on, void *who) {
    try {
        of(h)->notifyForeground();
        return of(h)->Load(payload, on, who) ? 1 : 0;
    } catch (...) { return 0; }
}

// The answer ("Ok", "BufferFull", or what went wrong) is copied into `out`.
int nf_feed(void *h, const char *payload, char *out, int room) {
    try {
        std::string got = of(h)->Feed(payload);
        std::snprintf(out, room, "%s", got.c_str());
        return 1;
    } catch (...) {
        std::snprintf(out, room, "threw");
        return 0;
    }
}

int nf_play(void *h) { GUARD(of(h)->Play()) }
int nf_pause(void *h) { GUARD(of(h)->Pause()) }
int nf_seek(void *h, const char *millis) { GUARD(of(h)->Seek(millis)) }
int nf_flush(void *h) { GUARD(of(h)->flush()) }
int nf_eos(void *h) { GUARD(of(h)->pushEOS()) }
int nf_rate(void *h, const char *payload) { GUARD(of(h)->SetPlayRate(payload)) }

int64_t nf_now(void *h) {
    try { return of(h)->getCurrentPlaytime(); } catch (...) { return -1; }
}

void nf_close(void *h) {
    try {
        of(h)->Unload();
        delete of(h);
    } catch (...) {}
}

}
