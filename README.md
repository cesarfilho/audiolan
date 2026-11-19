# Audiolan

Aplicativo desktop de voz em tempo real entre dois computadores na mesma rede local. A conexão é direta: um dispositivo anuncia o serviço e o outro o encontra; os dois enviam e recebem áudio simultaneamente. O projeto não depende de internet e não grava áudio.

## Estado do projeto

O transporte LAN e o pipeline de voz estão implementados em Rust: UDP, handshake, descoberta mDNS, Opus a 48 kHz, captura/reprodução CPAL e buffer de jitter. Os binários cliente e servidor usam a mesma GUI iced.

Está aprovado o próximo escopo da aplicação: descoberta de computadores com seleção explícita, controles básicos acessíveis, medição da qualidade de conexão, analisador FFT/RMS/fase, equalizador e efeitos de voz opcionais. A interface será uma aplicação de software moderna que acompanha o tema do sistema, sem metáfora de equipamento de áudio. O Linux compatível com Omarchy é o alvo inicial; Windows 11 permanece como alvo portátil.

O plano e os protótipos ficam em [`docs/superpowers`](docs/superpowers). A prévia interativa atual é [`audiolan-modern-app.html`](docs/superpowers/specs/2026-11-19-audiolan-modern-app.html).

## Produtos

- **Servidor:** anuncia Audiolan na rede local e aceita uma conexão por vez.
- **Cliente:** encontra serviços Audiolan e inicia uma conexão direta com um servidor.
- **Mini controle planejado:** janela opcional sempre no topo, com mudo do microfone e volume de saída sincronizados com a janela principal.

Cada sessão é ponto a ponto, full-duplex e limitada a um servidor e um cliente. Mais de um servidor pode aparecer na descoberta, mas cada instância só participa de uma chamada por vez.

## Arquitetura

- `crates/proto`: datagramas UDP, cabeçalho e tipos de mensagem; porta padrão `47823`.
- `crates/net`: worker Tokio em thread própria, descoberta/anúncio mDNS e transporte UDP. A GUI drena eventos sem bloquear.
- `crates/audio`: captura e reprodução via CPAL, codificação/decodificação Opus, mute, ganhos e buffer de jitter.
- `crates/app`: GUI iced compartilhada pelos dois lados.
- `crates/server` e `crates/client`: executáveis finos que iniciam a aplicação com o papel correspondente.

Decisões de produto e limites estão em [`AGENTS.md`](AGENTS.md); o escopo aprovado está descrito na [especificação](docs/superpowers/specs/2026-11-19-audiolan-console-ui.md) e no [plano de implementação](docs/superpowers/plans/2026-11-19-audiolan-console-ui.md).

## Requisitos de desenvolvimento

- Rust e Cargo (toolchain estável).
- Linux: bibliotecas de desenvolvimento ALSA, `pkg-config`, CMake e libopus.
- CPAL usa ALSA/PipeWire no Linux e WASAPI no Windows.
- Para compilar o alvo Windows a partir do Linux será necessário configurar o alvo MSVC, `cargo-xwin`/SDK e compilador cruzado. A execução do áudio e o comportamento de janelas ainda precisam de validação em Windows 11.

## Compilar e executar

```sh
cargo build --workspace
cargo run -p audiolan-server
cargo run -p audiolan-client
```

Inicie o servidor em um computador e o cliente em outro na mesma rede local. Ambos precisam permitir tráfego UDP na porta `47823` e descoberta mDNS multicast.

## Testes

```sh
cargo test --workspace
cargo test -p audiolan-net -- --ignored
cargo test -p audiolan-audio -- --ignored
cargo test -p audiolan-audio --test devices -- --ignored --nocapture
```

Os testes marcados como `ignored` precisam de rede multicast ou dispositivos físicos de áudio e devem ser executados manualmente no hardware correspondente.

## Limites e segurança

- Sem chat, gravação, encaminhamento para vários clientes ou dependência de internet.
- O tráfego fica na rede local; o protocolo atual não implementa criptografia nem autenticação. Não use para transmitir conteúdo sensível em redes não confiáveis.
- Não escreva logs nos callbacks CPAL: isso já causou stalls perceptíveis nos streams.
