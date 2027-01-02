// Trusted desktop only. X decides when to recognize, review or send.
// A rendered draft is bound to its recording, editor state and exact text.
function dictation({send, editor, render, finish, append, countdown, clear, submit, fail}) {
  let serial = 0, active;
  function end(cancel) {
    const s = active;
    if (!s) return;
    active = undefined;
    clearTimeout(s.timer);
    if (cancel) send('cancel', {token:s.id});
    clear();
  }
  function start() {
    end(true);
    const id = ++serial;
    active = {id, phase:'listen', changed:false, elapsed:0, sampled:performance.now()};
    send('record', {token:id});
  }
  function post(signal) {
    const s = active;
    if (!s) return;
    const box = editor();
    const ms = s.elapsed + Math.floor(performance.now()-s.sampled);
    s.sent = Math.max(ms, s.sent || 0);
    send('dictation', {token:s.id, ms:s.sent, signal,
      input:box.text, safe:box.safe && !s.changed});
  }
  function interrupt() {
    const s = active;
    if (!s) return;
    if (s.phase === 'pending') return end(true);
    if (!s.changed) {
      s.changed = true;
      post('interrupt');
    }
  }
  function manual() {
    if (active?.phase !== 'listen') return;
    active.phase = 'closing';
    finish(active.id);
  }
  function schedule(s, ms) {
    countdown(Math.ceil(ms/1000));
    s.timer = setTimeout(() => {
      if (s === active) post('tick');
    }, Math.min(ms,1000));
  }
  function receive(r) {
    const s = active;
    if (!s || r.token !== s.id) return;
    if (r.event === 'level' && s.phase === 'listen') {
      s.elapsed = r.ms;
      s.sampled = performance.now();
      render(r);
      post({level:{volume:Math.round(r.volume*10000)}});
    } else if (r.event === 'transcribing') {
      if (s.phase === 'listen' || s.phase === 'closing') {
        // Only the capture provider can confirm this recording actually had audio.
        s.phase = 'recognize';
        post({finish:{audible:true}});
      }
    } else if (r.event === 'dictated' && s.phase !== 'pending' && s.phase !== 'result') {
      if (r.error) {
        end(true);
        return fail(r.error);
      }
      if (s.phase !== 'recognize') return;
      s.phase = 'result';
      s.capped = !!r.capped;
      post({recognized:{text:r.text || '',capped:s.capped}});
    } else if (r.event === 'dictation') {
      if (r.error) {
        end(true);
        return fail(r.error);
      }
      const {step, remaining_ms:ms, append:text} = r.reply;
      if (step === 'cancelled') {
        end(true);
        fail(s.phase === 'result' ? 'No speech recognized. Try again.' : 'No sustained speech detected. Recording stopped.');
      } else if (step === 'recognize' && s.phase === 'listen') {
        s.phase = 'recognize';
        finish(s.id);
      } else if (step === 'wait_more' && s.phase === 'listen') {
        render({remaining:ms});
      } else if (step === 'review' || step === 'countdown') {
        if (text && s.phase === 'result') append(text,s.capped);
        const box = editor();
        if (step !== 'countdown' || s.changed || !box.safe || box.text !== text || !text) {
          return end(step === 'countdown');
        }
        s.phase = 'pending';
        s.text = text;
        schedule(s,ms);
      } else if (s.phase === 'pending' && step === 'ignored' && ms > 0) {
        schedule(s,ms);
      } else if (s.phase === 'pending' && step === 'send') {
        const box = editor();
        end(false);
        if (!s.changed && box.safe && box.text === s.text) submit();
      }
    }
  }
  return {start, receive, manual, interrupt, cancel:()=>end(true),
    pending:()=>active?.phase === 'pending'};
}
