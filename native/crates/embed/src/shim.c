// A narrow C interface over llama.h for embedding text: open a model,
// tokenize, embed packed sequences, close. Rust calls only these, so
// llama.cpp's structs (which change between releases) stay on this side.

#include <math.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "llama.h"

typedef struct {
    struct llama_model *model;
    struct llama_context *ctx;
    const struct llama_vocab *vocab;
    int dim;
    int n_batch;
    int n_seq;
} nl_embedder;

// Every live model and context, so they can be freed before the process
// exits: ggml's Metal device is a static whose destructor asserts that no
// buffers remain, so a process exiting with a model loaded aborts. Decodes
// hold the lock shared; the exit handler takes it exclusively, waiting for
// any decode in flight, frees everything, and refuses later calls.
#define NL_MAX 32
static pthread_rwlock_t nl_lock = PTHREAD_RWLOCK_INITIALIZER;
static struct llama_model *nl_models[NL_MAX];
static nl_embedder *nl_contexts[NL_MAX];
static int nl_exiting = 0;

static void nl_track(void **slots, void *item, void *remove) {
    for (int i = 0; i < NL_MAX; i++) {
        if (slots[i] == remove) {
            slots[i] = item;
            return;
        }
    }
}

static void nl_exit(void) {
    pthread_rwlock_wrlock(&nl_lock);
    nl_exiting = 1;
    for (int i = 0; i < NL_MAX; i++) {
        if (nl_contexts[i]) {
            llama_free(nl_contexts[i]->ctx);
            nl_contexts[i]->ctx = NULL;
        }
    }
    for (int i = 0; i < NL_MAX; i++) {
        if (nl_models[i]) {
            llama_model_free(nl_models[i]);
            nl_models[i] = NULL;
        }
    }
    pthread_rwlock_unlock(&nl_lock);
}

static void nl_log(enum ggml_log_level level, const char *text, void *data) {
    (void)data;
    if (level == GGML_LOG_LEVEL_ERROR) {
        fputs(text, stderr);
    }
}

// Loads a model (on Metal when gpu), to be shared by contexts.
struct llama_model *nl_load(const char *path, int gpu) {
    static int started = 0;
    if (!started) {
        llama_log_set(nl_log, NULL);
        llama_backend_init();
        started = 1;
    }
    struct llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = gpu ? 999 : 0;
    struct llama_model *model = llama_model_load_from_file(path, mp);
    if (!model) {
        return NULL;
    }
    pthread_rwlock_wrlock(&nl_lock);
    static int registered = 0;
    if (!registered) {
        // After the first load made ggml's Metal statics, so it runs first.
        atexit(nl_exit);
        registered = 1;
    }
    nl_track((void **)nl_models, model, NULL);
    pthread_rwlock_unlock(&nl_lock);
    return model;
}

void nl_unload(struct llama_model *model) {
    pthread_rwlock_wrlock(&nl_lock);
    if (!nl_exiting) {
        nl_track((void **)nl_models, NULL, model);
        llama_model_free(model);
    }
    pthread_rwlock_unlock(&nl_lock);
}

// A context embedding with `model`. pooling: -1 the model's own, else
// llama_pooling_type.
nl_embedder *nl_open(struct llama_model *model, int pooling, int n_batch, int n_seq) {
    struct llama_context_params cp = llama_context_default_params();
    cp.embeddings = true;
    cp.n_ctx = (uint32_t)n_batch;
    cp.n_batch = (uint32_t)n_batch;
    cp.n_ubatch = (uint32_t)n_batch;
    cp.n_seq_max = (uint32_t)n_seq;
    cp.kv_unified = true;
    if (pooling >= 0) {
        cp.pooling_type = (enum llama_pooling_type)pooling;
    }
    struct llama_context *ctx = llama_init_from_model(model, cp);
    if (!ctx || llama_pooling_type(ctx) == LLAMA_POOLING_TYPE_NONE) {
        if (ctx) llama_free(ctx);
        return NULL;
    }
    nl_embedder *e = calloc(1, sizeof *e);
    e->model = model;
    e->ctx = ctx;
    e->vocab = llama_model_get_vocab(model);
    e->dim = llama_model_n_embd_out(model);
    e->n_batch = n_batch;
    e->n_seq = n_seq;
    pthread_rwlock_wrlock(&nl_lock);
    nl_track((void **)nl_contexts, e, NULL);
    pthread_rwlock_unlock(&nl_lock);
    return e;
}

int nl_dim(const nl_embedder *e) { return e->dim; }

// Tokens of `text` (with the model's special tokens), at most `max`; the
// count, or -needed when `max` is too small.
int nl_tokenize(const nl_embedder *e, const char *text, int len, int32_t *tokens, int max) {
    return llama_tokenize(e->vocab, text, len, tokens, max, true, true);
}

// Embeds `n` sequences packed in `tokens` (lengths in `lens`, total at most
// n_batch, n at most n_seq) into `out` (n * dim floats), each L2-normalized.
int nl_embed(nl_embedder *e, const int32_t *tokens, const int32_t *lens, int n, float *out) {
    int total = 0;
    for (int s = 0; s < n; s++) total += lens[s];
    if (n <= 0 || n > e->n_seq || total > e->n_batch) return -100;
    struct llama_batch batch = llama_batch_init(total, 0, 1);
    int at = 0;
    for (int s = 0; s < n; s++) {
        for (int i = 0; i < lens[s]; i++, at++) {
            batch.token[at] = tokens[at];
            batch.pos[at] = i;
            batch.n_seq_id[at] = 1;
            batch.seq_id[at][0] = s;
            batch.logits[at] = 1;
        }
    }
    batch.n_tokens = total;
    pthread_rwlock_rdlock(&nl_lock);
    if (nl_exiting || !e->ctx) {
        pthread_rwlock_unlock(&nl_lock);
        llama_batch_free(batch);
        return -102;
    }
    llama_memory_clear(llama_get_memory(e->ctx), true);
    int rc = llama_decode(e->ctx, batch);
    llama_batch_free(batch);
    if (rc != 0) {
        pthread_rwlock_unlock(&nl_lock);
        return rc;
    }
    for (int s = 0; s < n; s++) {
        const float *v = llama_get_embeddings_seq(e->ctx, s);
        if (!v) {
            pthread_rwlock_unlock(&nl_lock);
            return -101;
        }
        double norm = 0;
        for (int i = 0; i < e->dim; i++) norm += (double)v[i] * v[i];
        float scale = norm > 0 ? (float)(1.0 / sqrt(norm)) : 0.0f;
        for (int i = 0; i < e->dim; i++) out[(size_t)s * e->dim + i] = v[i] * scale;
    }
    pthread_rwlock_unlock(&nl_lock);
    return 0;
}

void nl_close(nl_embedder *e) {
    if (!e) return;
    pthread_rwlock_wrlock(&nl_lock);
    nl_track((void **)nl_contexts, NULL, e);
    if (e->ctx) llama_free(e->ctx);
    pthread_rwlock_unlock(&nl_lock);
    free(e);
}
