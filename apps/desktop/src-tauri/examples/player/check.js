// Corre na página verdadeira, com a CSP verdadeira. O resultado vai no título, que o exemplo ouve.
addEventListener("DOMContentLoaded", () => {
  const address = (name) => window.__TAURI_INTERNALS__.convertFileSrc(name, "forensight-media");

  // Toca se abre, diz quanto dura e consegue saltar para perto do fim.
  const plays = ([tag, name]) =>
    new Promise((resolve) => {
      const player = document.createElement(tag);
      player.muted = true;
      player.preload = "auto";
      const end = (what) => resolve(`${name}: ${what}`);
      player.onerror = () => end(`erro ${player.error?.code} ${player.error?.message}`);
      player.onloadeddata = () => {
        player.onseeked = () => end(player.currentTime > 0.5 ? "sim" : `parou em ${player.currentTime}`);
        player.currentTime = player.duration * 0.9;
      };
      setTimeout(() => end("não acabou"), 30000);
      player.src = address(name);
      document.body.append(player);
    });

  // A CSP só abre o esquema para tocar.
  const closed = async () => {
    try {
      await fetch(address("caso.video.mp4"));
      return "fetch: aberto";
    } catch {
      return "fetch: sim";
    }
  };

  const files = [
    ["video", "caso.video.mp4"],
    ["audio", "caso.som.wav"],
    ["audio", "caso.voz.ogg"],
  ];
  Promise.all([...files.map(plays), closed()]).then((results) => {
    document.title = `RESULTADO|${results.join("|")}`;
  });
});
