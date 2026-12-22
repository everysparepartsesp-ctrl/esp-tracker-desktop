// First-run / change-email page. Bundled page only. The one allowed command is save_device_email;
// the address is checked again in Rust. The address is never shown back or logged here.
(function () {
  var APP = "https://ops.everyspareparts.com/";
  var input = document.getElementById("email");
  var save = document.getElementById("save");
  var cancel = document.getElementById("cancel");
  var error = document.getElementById("error");
  var busy = false;

  if (/(^|[?&])change=1(&|$)/.test(window.location.search)) {
    cancel.hidden = false;
    cancel.addEventListener("click", function () { window.location.href = APP; });
  }

  function show(msg) { error.textContent = msg; error.hidden = !msg; }

  function submit() {
    if (busy) { return; }
    var internals = window.__TAURI_INTERNALS__;
    if (!internals || typeof internals.invoke !== "function") {
      show("This page cannot save here. Restart the app."); return;
    }
    busy = true; save.disabled = true; show("");
    internals.invoke("save_device_email", { email: input.value })
      .then(function () { show("Saved. Opening ESP Tracker..."); })
      .catch(function () {
        busy = false; save.disabled = false;
        show("Please enter one valid email address, for example name@company.com");
      });
  }

  save.addEventListener("click", submit);
  input.addEventListener("keydown", function (e) { if (e.key === "Enter") { submit(); } });
  input.focus();
})();
