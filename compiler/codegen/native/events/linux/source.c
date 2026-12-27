// Single synthetic source. Only the module owner submits work.
#define pr_fmt(fmt) "XR38L " fmt
#include "event.h"
#include <linux/completion.h>
#include <linux/init.h>
#include <linux/jiffies.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/slab.h>
#include <linux/workqueue.h>

enum scenario { NORMAL, INFLIGHT, FAIL_PRE_PUBLISH };
static unsigned int mode;
static long generation = 1;
module_param(mode, uint, 0);
module_param(generation, long, 0);
MODULE_PARM_DESC(mode, "0 normal, 1 stop during first ticket, 2 fail before publish");
MODULE_PARM_DESC(generation, "Positive run label, choose a fresh value on reload");

struct source {
	struct x_event state;
	struct mutex lock;
	struct delayed_work work;
	struct completion accepted;
	struct completion resume;
	unsigned int rejected;
	bool late;
	bool failed;
};

static struct source *active;

static void count_event(struct work_struct *work)
{
	struct source *s = container_of(to_delayed_work(work), struct source, work);
	struct x_event *e = &s->state;
	int n, rc;
	long long ticket;
	unsigned long gate;

	for (n = 1; n <= (mode == NORMAL && !s->late ? 10 : 1); ++n) {
		mutex_lock(&s->lock);
		rc = x_transition(e, X_BEGIN, generation, n);
		if (rc) {
			s->rejected++;
			pr_info("reject gen=%ld late=%d rc=%d stage=%u\n",
				generation, s->late, rc, e->stage);
			if (!s->late || rc != X_PHASE)
				s->failed = true;
			mutex_unlock(&s->lock);
			return;
		}
		ticket = e->sequence;
		pr_info("begin gen=%ld seq=%lld delta=%d ctx=work\n",
			generation, ticket, n);
		mutex_unlock(&s->lock);

		if (mode == INFLIGHT && !s->late) {
			complete(&s->accepted);
			gate = wait_for_completion_timeout(&s->resume, msecs_to_jiffies(5000));
			pr_info("gate gen=%ld signalled=%d\n", generation, !!gate);
			if (!gate)
				s->failed = true;
		}

		mutex_lock(&s->lock);
		rc = x_transition(e, X_FINISH, generation, ticket);
		pr_info("finish gen=%ld seq=%lld total=%lld rc=%d\n",
			generation, ticket, e->total, rc);
		if (rc || s->late)
			s->failed = true;
		mutex_unlock(&s->lock);
		if (rc)
			return;
	}
}

/* Owner context only. Never wait for a worker while holding its lock.
 * late and failed are inspected by the owner only after the matching flush.
 */
static bool stop_source(struct source *s, bool inject)
{
	struct x_event *e = &s->state;
	int rc, again;
	bool pending, waited, queued = false;

	mutex_lock(&s->lock);
	rc = x_transition(e, X_STOP, generation, 0);
	pending = !!e->pending_delta;
	again = x_transition(e, X_STOP, generation, 0);
	pr_info("stop gen=%ld pending=%d rc=%d repeat=%d\n",
		generation, pending, rc, again);
	mutex_unlock(&s->lock);
	complete(&s->resume);
	waited = flush_delayed_work(&s->work);
	pr_info("joined gen=%ld waited=%d\n", generation, waited);
	if (inject) {
		s->late = true;
		pr_info("inject gen=%ld late=1\n", generation);
		queued = schedule_delayed_work(&s->work, 1);
		flush_delayed_work(&s->work);
	}
	/* No producers remain. A false flush return can mean already idle. */
	rc = rc || again || (inject && !queued) || s->failed ||
		pending != (mode == INFLIGHT) || s->rejected != inject;
	if (mode == NORMAL)
		rc |= e->sequence != 10 || e->total != 55;
	else if (mode == INFLIGHT)
		rc |= e->sequence != 1 || e->total != 1;
	else
		rc |= e->sequence != 0 || e->total != 0;
	again = x_transition(e, X_QUIESCED, generation, 0);
	pr_info("drain gen=%ld accepted=%lld rejected=%u total=%lld pending=%d rc=%d\n",
		generation, e->sequence, s->rejected, e->total, !!e->pending_delta, again);
	return !rc && !again && !e->pending_delta;
}

static void dispose(struct source *s, bool passed)
{
	int rc = x_transition(&s->state, X_RELEASE, generation, 0);

	pr_info("release gen=%ld stage=%u rc=%d checks=%d\n",
		generation, s->state.stage, rc, passed && !rc);
	mutex_destroy(&s->lock);
	kfree(s);
	pr_info("freed gen=%ld\n", generation);
}

static int __init xr_start(void)
{
	struct source *s;
	int rc;
	bool arrived, ok;

	if (mode > FAIL_PRE_PUBLISH || generation <= 0)
		return -EINVAL;
	pr_info("init gen=%ld mode=%u\n", generation, mode);
	s = kzalloc(sizeof(*s), GFP_KERNEL);
	if (!s)
		return -ENOMEM;
	mutex_init(&s->lock);
	init_completion(&s->accepted);
	init_completion(&s->resume);
	INIT_DELAYED_WORK(&s->work, count_event);
	rc = x_transition(&s->state, X_PREPARE, generation, 0);
	pr_info("prepare gen=%ld rc=%d\n", generation, rc);
	if (rc) {
		mutex_destroy(&s->lock);
		kfree(s);
		return -EINVAL;
	}
	if (mode == FAIL_PRE_PUBLISH) {
		pr_info("injected gen=%ld before_publish\n", generation);
		dispose(s, stop_source(s, false));
		return -EIO;
	}
	rc = x_transition(&s->state, X_PUBLISH, generation, 0);
	pr_info("publish gen=%ld rc=%d\n", generation, rc);
	if (rc || !schedule_delayed_work(&s->work, 0)) {
		stop_source(s, false);
		dispose(s, false);
		return -EIO;
	}
	if (mode == INFLIGHT) {
		arrived = wait_for_completion_timeout(&s->accepted, msecs_to_jiffies(3000)) != 0;
		ok = stop_source(s, true);
		if (!arrived || !ok) {
			pr_err("miss gen=%ld arrived=%d\n", generation, arrived);
			dispose(s, false);
			return -EIO;
		}
	} else {
		flush_delayed_work(&s->work);
	}
	active = s;
	pr_info("loaded gen=%ld\n", generation);
	return 0;
}

static void __exit xr_exit(void)
{
	bool ok = mode == INFLIGHT || stop_source(active, true);

	dispose(active, ok);
	active = NULL;
	pr_info("unload gen=%ld\n", generation);
}

module_init(xr_start);
module_exit(xr_exit);
MODULE_DESCRIPTION("X R38 isolated synthetic event lifecycle");
MODULE_LICENSE("Proprietary");
