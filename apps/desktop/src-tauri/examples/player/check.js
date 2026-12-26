// Corre na página verdadeira, com a CSP verdadeira. O resultado vai no título, que o exemplo ouve.
addEventListener("DOMContentLoaded", () => {
  const address = (name) => window.__TAURI_INTERNALS__.convertFileSrc(name, "forensight-media");
  const within = (seconds, name, work) =>
    Promise.race([
      new Promise(work),
      new Promise((resolve) => setTimeout(() => resolve("não acabou"), seconds * 1000)),
    ]).then((result) => `${name}: ${result}`);

  // Abre, salta para perto do fim, volta ao princípio e toca. De um vídeo, também se vê a imagem.
  const plays = (name, picture) =>
    within(30, name, (resolve) => {
      const player = document.createElement("video");
      player.muted = true;
      player.preload = "auto";
      player.onerror = () => resolve(`erro ${player.error?.code} ${player.error?.message}`);
      player.onloadeddata = () => {
        if (player.videoWidth > 0 !== picture) return resolve(`largura ${player.videoWidth}`);
        player.onseeked = () => {
          if (player.currentTime < 0.5) return resolve(`parou em ${player.currentTime}`);
          player.onseeked = null;
          player.ontimeupdate = () => {
            if (player.currentTime > 0.3 && player.currentTime < player.duration * 0.8) resolve("sim");
          };
          player.currentTime = 0;
          player.play().catch((error) => resolve(`não toca: ${error}`));
        };
        player.currentTime = player.duration * 0.9;
      };
      player.src = address(name);
      document.body.append(player);
    });

  // A CSP só abre o esquema para tocar. Só conta se foi ela que o fechou.
  const closed = within(10, "fetch fechado", (resolve) => {
    addEventListener("securitypolicyviolation", (event) => {
      if (event.effectiveDirective === "connect-src") resolve("sim");
    });
    fetch(address("caso.video.mp4")).catch(() => undefined);
  });

  // Se a janela descarregasse, isto ficava na pasta das transferências, onde o exemplo o procura.
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob(["FORENSIGHT"]));
  link.download = "forensight-view-002.txt";
  document.body.append(link);
  link.click();

  Promise.all([
    plays("caso.video.mp4", true),
    plays("caso.som.wav", false),
    plays("caso.voz.ogg", false),
    closed,
  ]).then((results) => {
    document.title = `RESULTADO|${results.join("|")}`;
  });
});
