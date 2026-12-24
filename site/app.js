// Tab screenshot dan tombol keyboard halaman (1–6, f, i, g), seperti shelm.
(() => {
  const captions = {
    "hosts": "All your servers in one list. The ones you're connected to show live CPU and RAM use.",
    "terminal-split": "Two terminals side by side in one tab. Both share one login.",
    "sftp": "Move files with SFTP (file transfer over SSH): your computer on the left, the server on the right.",
    "forwards": "Port forwarding connects your computer to services inside your server, such as a database.",
    "snippets": "Snippets are commands you save once and run on one server or many.",
    "wizard": "Add a server in five steps. shelm can create a login key for you.",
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
