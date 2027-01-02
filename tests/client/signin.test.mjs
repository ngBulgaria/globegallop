// Signing in (client/js/signin.js), as globegallop.fun's profile page (account.js)
// does it; airace.fun's account is the same but for how it is drawn.
import "./setup.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const elements = new Map();
function element(id) {
  const heard = {};
  const classes = new Set();
  return {
    id, hidden: false, disabled: false, checked: false, value: "", textContent: "",
    classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)), contains: (c) => classes.has(c) },
    addEventListener: (type, fn) => (heard[type] = fn),
    fire: (type, event = {}) => heard[type]({ preventDefault() {}, ...event }),
    focus() {},
  };
}
const $ = (id) => elements.get(id) ?? elements.set(id, element(id)).get(id);
globalThis.document = { getElementById: $ };

const asked = [];
let answers = [];
globalThis.fetch = async (path, { method, body }) => {
  asked.push([method, path, body && JSON.parse(body)]);
  const [status, data] = answers.shift();
  return { ok: status < 400, status, json: async () => data };
};
globalThis.confirm = () => true;
const settled = () => new Promise((done) => setTimeout(done));

const { Account } = await import("../../client/js/account.js");
const { setConsent } = await import("../../client/js/storage.js");

function account() {
  const changes = [];
  asked.length = 0;
  const a = new Account({ onChange: (state) => changes.push(state), needConsent: () => changes.push("consent") });
  return { a, changes };
}

test("a code is sent and typed in, and the page knows who it is", async () => {
  setConsent(true);
  const { a, changes } = account();
  answers = [
    [200, {}],
    [400, { error: "wrong_code", attempts_left: 1 }],
    [200, { enabled: true, signed_in: true, name: "Ada" }],
  ];
  $("acct-email").value = " ada@example.com ";
  $("acct-email").fire("keydown", { key: "Enter" });
  await settled();
  assert.deepEqual(asked.pop(), ["POST", "/auth/start", { email: "ada@example.com" }]);
  assert.equal($("acct-code-row").hidden, false);

  $("acct-code").value = "123 456";
  $("acct-verify").fire("click");
  await settled();
  assert.deepEqual(asked.pop(), ["POST", "/auth/verify", { email: "ada@example.com", code: "123456" }]);
  assert.equal($("acct-msg").textContent, "Wrong code, 1 try left.");
  assert.ok(!a.signedIn && !changes.length);

  $("acct-verify").fire("click");
  await settled();
  assert.ok(a.signedIn && changes.length === 1 && $("acct-form").hidden);
  assert.equal($("acct-status").textContent, "Signed in · “Ada” is yours");
});

test("the airace.fun switch goes back if the server refuses", async () => {
  const { a, changes } = account();
  a.state = { enabled: true, signed_in: true, name: "Ada", shown_on_airace: false };
  answers = [[500, { error: "server" }], [200, {}]];
  $("acct-airace").checked = true;
  $("acct-airace").fire("change");
  await settled();
  assert.ok(!$("acct-airace").checked && !changes.length);
  $("acct-airace").checked = true;
  $("acct-airace").fire("change");
  await settled();
  assert.ok($("acct-airace").checked && changes[0].shown_on_airace);
});

test("no sign-in without the cookie choice", () => {
  setConsent(false);
  const { changes } = account();
  $("acct-open").fire("click");
  $("acct-handoff").fire("click");
  assert.deepEqual(changes, ["consent", "consent"]);
});
