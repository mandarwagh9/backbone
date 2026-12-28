// Sets the theme that the person chose before the first paint. It is loaded as a plain script, because
// a module would run too late. `shell-settings.mjs` writes the value.
try {
  const theme = localStorage.getItem("backbone-theme");
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
} catch {
  // The browser allows no storage, so the page looks as the computer does.
}
