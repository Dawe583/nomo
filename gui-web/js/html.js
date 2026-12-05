// HTML boundary helpers for the preview's string templates. Agent, ledger,
// provider and API values are untrusted text at every innerHTML boundary.
window.NOMO_HTML = (function () {
  function esc(value) {
    return String(value == null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function toneClass(value) {
    var v = String(value == null ? "" : value).toLowerCase();
    return /^r[0-3]$/.test(v) ? v : "r3";
  }

  function safeUrl(value, protocols, hostAllowed) {
    var allowed = protocols || ["https:"];
    try {
      var url = new URL(String(value == null ? "" : value), window.location.href);
      if (url.username || url.password) return "#";
      if (allowed.indexOf(url.protocol) < 0) return "#";
      if (hostAllowed && !hostAllowed(url.hostname)) return "#";
      return url.href;
    } catch (e) {
      return "#";
    }
  }

  return { esc: esc, toneClass: toneClass, safeUrl: safeUrl };
})();
