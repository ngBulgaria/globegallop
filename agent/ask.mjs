// Asking a model on OpenRouter. The answer comes in pieces, so a long one doesn't time out on the way.

const URL_ = "https://openrouter.ai/api/v1/chat/completions";
// Free models are often busy: 1, 2, 4, 8 and 16 minutes between the tries.
const TRIES = 6;
const LONGEST_MS = 25 * 60_000;

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** What went wrong, in our own words: the service's may name the model or its maker, and the log is public. */
const REASONS = {
  400: "the request was refused", 401: "the key is wrong", 402: "no credit", 403: "not allowed", 404: "no such model, or nobody runs it now",
  408: "it took too long", 429: "busy",
};
class Failed extends Error {
  constructor(code) {
    const status = Number.isInteger(code) ? code : null;
    super([status, REASONS[status] ?? (status >= 500 ? "trouble on their side" : "it broke off")].filter(Boolean).join(": "));
    // A wrong key, no credit, no such model: asking again won't help.
    this.final = [400, 401, 402, 403, 404].includes(status);
  }
}

/** Only our own words, and of any other error not even its message: one about bad JSON quotes it. */
function reason(e) {
  if (e instanceof Failed) return e.message;
  return e?.name === "TimeoutError" ? "it took too long" : "the connection failed";
}

/**
 * messages: [{ role, content }]. Returns the answer's text; throws when the model can't be reached after a few tries.
 * Errors never name the model: the log is public.
 */
export async function ask(model, messages, { key, log = console.log, fetcher = fetch, pause = wait }) {
  let last = "";
  for (let attempt = 1; attempt <= TRIES; attempt++) {
    try {
      const text = await once(model, messages, key, fetcher);
      if (text.trim()) return text;
      last = "an empty answer";
    } catch (e) {
      last = reason(e);
      if (e.final) break;
    }
    log(`  no answer (${last}), try ${attempt} of ${TRIES}`);
    if (attempt < TRIES) await pause(60_000 * 2 ** (attempt - 1));
  }
  throw new Error(`the model didn't answer: ${last}`);
}

async function once(model, messages, key, fetcher) {
  const response = await fetcher(URL_, {
    method: "POST",
    headers: { Authorization: `Bearer ${key}`, "Content-Type": "application/json" },
    body: JSON.stringify({ model, messages, stream: true, max_tokens: 60_000 }),
    signal: AbortSignal.timeout(LONGEST_MS),
  });
  if (!response.ok) {
    await response.body?.cancel();
    throw new Failed(response.status);
  }
  let text = "";
  for await (const event of events(response.body)) {
    if (event.error) throw new Failed(event.error.code);
    text += event.choices?.[0]?.delta?.content ?? "";
  }
  return text;
}

/** The JSON events of a server-sent stream (comments and the closing [DONE] left out). */
export async function* events(body) {
  const decoder = new TextDecoder();
  let rest = "";
  for await (const bytes of body) {
    rest += decoder.decode(bytes, { stream: true });
    const lines = rest.split("\n");
    rest = lines.pop();
    for (const line of lines) {
      const data = line.startsWith("data:") ? line.slice(5).trim() : "";
      if (data && data !== "[DONE]") yield JSON.parse(data);
    }
  }
}
