// Local Retry screen. No IPC: it only checks that the site host answers, then goes back to the app.
(function () {
  var APP = "https://ops.everyspareparts.com/";
  var PROBE = APP + "cdn-cgi/trace";
  var btn = document.getElementById("retry");
  var busy = false;

  function check() {
    if (busy) { return; }
    busy = true; btn.disabled = true;
    // no-cors: any answer (even a redirect) means the network works; only a network failure rejects.
    fetch(PROBE, { mode: "no-cors", cache: "no-store", redirect: "manual" })
      .then(function () { window.location.href = APP; })
      .catch(function () { busy = false; btn.disabled = false; });
  }

  btn.addEventListener("click", check);
  window.addEventListener("online", check);
  setInterval(check, 5000);
})();
