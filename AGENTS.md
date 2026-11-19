# AGENTS.md

## O que é isto

`audiolan` — um app de **voz e áudio** em tempo real feito em Rust: dois dispositivos se conectam diretamente na rede local, um roda como **servidor** e o outro como **cliente**, transmitindo áudio entre eles (sem dependência de internet).

## Features (escopo decidido)

- **Voz/áudio em tempo real** entre dois dispositivos na LAN (captura de microfone → envio → reprodução).
- Topologia fixa: **um servidor, um cliente** — sem fan-out para múltiplos clientes.
- Texto/chat não é o foco; o foco é áudio.

Decisões tomadas:

- **Transporte: UDP** — sem retransmissão; perda de pacote tolerada em favor de baixa latência.
- **Codec: Opus @ 48 kHz** — usar crate `opus` (requer libopus no sistema).
- **Interface: gráfica com `iced`** — os dois lados rodando a mesma GUI.
- **Descoberta: mDNS** — servidor registra serviço `_audiolan._udp.local` via crate `mdns-sd`; cliente procura o serviço em vez de digitar IP.
- **Latência: ~500ms+ tolerável** — buffer maior aceito em favor de estabilidade; não otimizar agressivamente para latência mínima.
- **Full-duplex nos dois dispositivos** — ambos têm mic e alto-falante; o "servidor" é só quem organiza a conexão, ele também fala e ouve.
- **Runtime: tokio** — rede e descoberta em async; captura de áudio (callback) fica fora do runtime.
- **Plataformas: Linux + Windows** — áudio via `cpal` (ALSA/PipeWire no Linux, WASAPI no Windows); testar build nas duas.
- **Controles da GUI: mute + medidor de nível + ajuste de volume** — além do indicador de conexão/status.
- **Sem gravação** — o app é só conversa em tempo real; nada é salvo em disco.

## GUI (direção aprovada)

Estilo dark minimalista tipo Linear/Arc — sem caixas ou bordas de painel; agrupamento por espaço negativo.

- Fundo quase-preto `#0A0A0C` com gradiente radial sutil; **um único** cor de acento: **menta `#00E5A0`** (status, waveform "falando", anel do mudo).
- Tipografia em 2 pesos: status em uppercase espacejado, dados/rodapé em mono.
- **O anel do botão de mudo central é o medidor de nível** (anel reage ao áudio ao vivo; substitui medidor separado).
- Waveform horizontal centrada como elemento herói (decoração + informação); ganha cor quando "falando".
- Sliders: linha fina + valor em mono; sem trilhos grossos.
- Estados: **desconectado** = tela de convite tipográfica ("dois dispositivos, uma rede"), não formulário; **conectando** = ponto pulsante; **conectado** = status hero + waveform + botão central.
- Animações: fade do status, pulso lento no ponto, anel reativo em tempo real. A UI nunca bloqueia esperando áudio (áudio em callback `cpal`, comunicação com `iced` via canal/subscription).

## Estado atual / primeiros passos

- Workspace com 6 crates; **rede e áudio funcionando** (UDP + handshake + mDNS; cpal + Opus 48 kHz + jitter buffer). GUI integrada aos dois.
- Comandos reais:

```sh
cargo build --workspace          # compila tudo
cargo test --workspace           # testes (protocolo + roundtrip Opus)
cargo test -p audiolan-net -- --ignored      # e2e de rede (requer mDNS multicast local)
cargo test -p audiolan-audio -- --ignored    # fumaça de áudio (requer microfone/saída)
cargo test -p audiolan-audio --test devices -- --ignored --nocapture  # lista dispositivos e amostras cruas
cargo run -p audiolan-server     # binário `server` (GUI)
cargo run -p audiolan-client     # binário `client` (GUI)
```

- Estrutura:
  - `crates/proto` — formato do datagrama UDP, porta 47823, serviço mDNS `_audiolan._udp.local.`
  - `crates/net` — worker em thread própria (runtime tokio current-thread); GUI fala com ele via `NetHandle::spawn/poll/send` (nunca bloqueia a UI). `CmdSender` (clonável) é o lado só-de-envio usado pelo áudio.
  - `crates/audio` — `AudioEngine`: captura cpal (48 kHz, downmix p/ mono, F32/I16/U16) → Opus 20 ms → `Command::SendAudio`; recepção → decoder → jitter buffer (~100 ms pré-buffer, reset acima de 0,5 s) → saída. Nível do microfone (RMS) e mudo/ganhos via atomics.
  - `crates/app` — GUI iced compartilhada; liga `NetEvent::Audio` ao `AudioEngine::play` e lê o nível real no tick.
  - `crates/server` / `crates/client` — bins finos que chamam `audiolan_app::run(role)`
- Pré-requisitos do sistema: `libopus` (pkg-config) e ALSA dev — presentes nesta máquina.
- Testes e2e (rede e áudio) estão `#[ignore]` (precisam de rede/dispositivos); rodar manualmente com os comandos acima.
- Armadilha de áudio: **não use `eprintln!`/logs dentro dos callbacks do cpal** — causa stalls de segundos no stream (já aconteceu).

## Armadilhas para sessões iniciais

- Todas as escolhas de arquitetura estão em "Decisões tomadas" acima — não troque UDP/Opus/iced/tokio/cpal silenciosamente; se precisar mudar, registre no arquivo.
- A GUI nunca deve bloquear esperando rede/áudio: rede vive no worker (`NetHandle::poll` no tick do iced), áudio vive em callbacks `cpal`.
- A topologia de dois dispositivos significa que não há fan-out para múltiplos clientes a projetar, a menos que o usuário peça; mantenha o servidor simples (o server aceita **um** peer; HELLO de outro endereço é ignorado).
- Somente LAN: não há TLS/certificados nem autenticação implícitos por padrão, mas confirme antes de transmitir qualquer coisa sensível.
