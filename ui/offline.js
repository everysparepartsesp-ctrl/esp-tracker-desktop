// Local Retry screen. No IPC, no network calls: Retry just goes back to the app.
// If the connection is still down, the app sends the window back to this screen.
(function () {
  var APP = "https://ops.everyspareparts.com/";
  document.getElementById("retry").addEventListener("click", function () {
    window.location.href = APP;
  });
})();
