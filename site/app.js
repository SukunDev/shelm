// Tab screenshot dan tombol keyboard halaman (1–6, f, i, g), seperti shelm.
(() => {
  const captions = {
    "hosts": "All your servers, organized in one place. See live CPU and RAM usage for connected hosts.",
    "terminal-split": "Work across multiple terminals in one tab. Use split panes to keep everything within reach.",
    "sftp": "Move files between your computer and server with a two-panel file browser.",
    "forwards": "Access services running on your server directly from your local machine using port forwarding.",
    "snippets": "Save commands once and run them whenever you need, on one server or across multiple hosts.",
    "wizard": "Add a new server in five simple steps. Generate an SSH login key right from shelm.",
  };
  const tabs = [...document.querySelectorAll('[role="tab"]')];
  const panel = document.getElementById("shot");
  const img = panel.querySelector("img");
  const caption = document.getElementById("caption");

  function select(tab, focus) {
    const name = tab.dataset.shot;
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
    }
    panel.setAttribute("aria-labelledby", tab.id);
    img.src = `img/${name}.webp`;
    img.alt = img.dataset[`alt${name.replace(/(^|-)(\w)/g, (_, __, c) => c.toUpperCase())}`] || "";
    caption.textContent = captions[name];
    img.classList.remove("swap");
    void img.offsetWidth;
    img.classList.add("swap");
    if (focus) tab.focus();
  }

  tabs.forEach((tab, i) => {
    tab.addEventListener("click", () => select(tab, false));
    tab.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (step) {
        e.preventDefault();
        select(tabs[(i + step + tabs.length) % tabs.length], true);
      }
    });
  });

  // Muat gambar lain di latar agar pergantian tab instan.
  window.addEventListener("load", () => {
    for (const t of tabs) new Image().src = `img/${t.dataset.shot}.webp`;
  });

  document.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented) return;
    const el = e.target;
    if (el.closest && el.closest("input, textarea, select, [contenteditable]")) return;
    const tab = tabs.find((t) => t.dataset.key === e.key);
    if (tab) {
      select(tab, false);
      document.getElementById("screens").scrollIntoView({ block: "nearest" });
      return;
    }
    const jump = { f: "features", i: "install" }[e.key];
    if (jump) document.getElementById(jump).scrollIntoView();
    if (e.key === "g") location.href = "https://github.com/SukunDev/shelm";
  });

  for (const btn of document.querySelectorAll(".copy")) {
    btn.addEventListener("click", async () => {
      const text = btn.parentElement.querySelector("code").textContent;
      try {
        await navigator.clipboard.writeText(text);
        btn.textContent = "Copied";
        btn.dataset.done = "";
      } catch {
        btn.textContent = "Copy failed";
      }
      setTimeout(() => {
        btn.textContent = "Copy";
        delete btn.dataset.done;
      }, 1600);
    });
  }
})();
