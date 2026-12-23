/** Texto da interface em português (pt-MZ), num só lugar. */
export const messages = {
  productName: "ForenSight",
  loading: "A carregar a versão…",
  version: (version: string) => `Versão ${version}`,
  broker: {
    starting: "Serviço de evidência: a arrancar…",
    active: "Serviço de evidência: ativo",
    unavailable:
      "Serviço de evidência: indisponível. A aplicação volta a tentar dentro de um minuto. Se continuar, feche-a e volte a abri-la.",
  },
  statusError:
    "Não foi possível obter a versão da aplicação. Feche a aplicação e volte a abri-la.",
};
