# AGENTS.md

## O que é isto

`audiolan` — um app único de **voz e áudio** em tempo real feito em Rust: dois dispositivos executam o mesmo binário e se conectam diretamente na rede local. Uma pessoa cria a sala; a outra encontra e conecta. Os dois enviam e recebem áudio simultaneamente, sem depender de internet.

## Features (escopo decidido)

- **Voz/áudio em tempo real** entre dois dispositivos na LAN (captura de microfone → envio → reprodução).
- Topologia fixa: **um servidor, um cliente** — sem fan-out para múltiplos clientes.
- Texto/chat não é o foco; o foco é áudio.

Decisões tomadas:

- **Transporte: UDP** — sem retransmissão; perda de pacote tolerada em favor de baixa latência.
- **Codec: Opus @ 48 kHz** — usar crate `opus` (requer libopus no sistema).
- **Interface: gráfica com `iced`** — o mesmo executável nos dois lados; a tela principal oferece “Criar chamada” e “Conectar”.
- **Descoberta: mDNS** — servidor registra serviço `_audiolan._udp.local` via crate `mdns-sd`; cliente procura o serviço em vez de digitar IP.
- **Latência: ~500ms+ tolerável** — buffer maior aceito em favor de estabilidade; não otimizar agressivamente para latência mínima.
- **Full-duplex nos dois dispositivos** — ambos têm mic e alto-falante; o "servidor" é só quem organiza a conexão, ele também fala e ouve.
- **Arbitragem de chamada** — o servidor aceita o primeiro HELLO válido; HELLOs de outros clientes recebem BYE, e a tentativa recusada é encerrada sem reconexão automática.
- **Aceite e privacidade** — antes de responder ao primeiro HELLO, o servidor apresenta a solicitação com o IP do par e espera a pessoa aceitar ou recusar. O microfone inicia mudo; somente uma ação explícita durante a chamada pode habilitar a transmissão.
- **Encerramento** — encerrar voluntariamente a chamada termina a sessão nos dois lados sem busca/serviço de reconexão automática. Quedas inesperadas continuam retomando a descoberta ou o serviço após uma breve pausa.
- **Dispositivos de áudio** — no Windows, cada chamada abre a entrada e a saída padrão do sistema. No Linux, a seleção feita na interface é usada na próxima chamada.
- **Runtime: tokio** — rede e descoberta em async; captura de áudio (callback) fica fora do runtime.
- **Plataformas: Linux + Windows** — um executável por plataforma; áudio via `cpal` (ALSA/PipeWire no Linux, WASAPI no Windows); testar build nas duas.
- **Controles da GUI: mute + medidor de nível + ajuste de volume** — além do indicador de conexão/status.
- **Sem gravação** — o app é só conversa em tempo real; nada é salvo em disco.
- **Atualizações** — consulte a última release estável pública de `cesarfilho/audiolan` no GitHub. Procure ao abrir, a cada 30 minutos e manualmente em Ajustes. Instale apenas após confirmação e verificação do tamanho e do SHA-256 do binário da plataforma. As chamadas continuam na LAN.

## GUI (direção aprovada)

Aplicação desktop profissional de voz, seguindo o modelo 2 da galeria em `docs/superpowers/specs/2026-11-19-audiolan-5-modelos-visuais.html` e sua especificação em `docs/superpowers/specs/2026-11-19-audiolan-player-portatil-design.md`. É software de comunicação com identidade visual de player MP3 portátil — não imita equipamento físico. Na página Chamada, use um cabeçalho compacto e um painel principal de voz; computadores próximos, qualidade da rede e acesso ao áudio avançado ficam ao lado no desktop e abaixo do player em janelas estreitas. Áudio avançado e Configurações permanecem páginas dedicadas acessíveis pelo cabeçalho.

- A GUI acompanha o tema claro/escuro do sistema em tempo real; se a preferência não estiver disponível, usa o tema escuro.
- Legendas funcionais têm no mínimo 12 px, e rótulos de navegação compacta continuam compreensíveis.
- Ao abrir, o app já procura computadores Audiolan ativos na LAN. A tela principal permite alternar para “Criar chamada”; não há tela de boas-vindas separada.
- A página Chamada mostra o par, visores separados para os níveis reais do microfone e da saída, mute, ganho de microfone, volume, qualidade da rede e desconexão. O resumo de rede fica visível e as métricas abrem no diagnóstico. A lista usa serviços mDNS reais. Em falha ao abrir o áudio, informe o problema e ofereça acesso aos dispositivos.
- O teste de áudio da descoberta só abre a entrada após ação explícita. O teste mede o microfone e toca um tom curto local, sem enviar ou gravar voz. Libere seus dispositivos antes de abrir o áudio de uma chamada.
- Em perda de conexão, informe o motivo na tela principal e no modo mini se ele estiver ativo; retome a descoberta/serviço automaticamente com uma breve pausa.
- Em solicitação recebida, exiba o IP do chamador e ações explícitas de aceitar/recusar; não estabeleça a sessão nem abra o microfone antes do aceite. O botão de microfone começa em mudo e só funciona quando a chamada está ativa.
- Indicadores de rede mostram classificação, RTT, jitter e perda; antes de haver amostras mostram “Aguardando dados”.
- A página “Áudio avançado” oferece Analisador (RMS e espectros FFT de entrada/saída; fase relativa somente quando existir uma referência válida), Equalizador de cinco bandas e Efeitos de voz (gate, compressor e presença). Os efeitos começam desligados.
- Em janelas compactas, priorize descoberta antes da chamada e controles básicos durante a chamada; a análise avançada inline começa recolhida e segue acessível pela navegação.
- Configurações informa o papel desta instância, aparência ativa, descoberta mDNS e transporte de áudio; não apresente controles para funções que não existem na API.
- O modo mini transforma a janela principal em um controle compacto, com estado do par, mute, volume de saída, encerramento e expansão. Usa sempre no topo enquanto compacto, sujeito às limitações do compositor. Mantenha foco de teclado visível nos controles essenciais da chamada e uma opção de reduzir o movimento do visor.
- Paleta grafite em camadas e tipografia legível conforme o protótipo. Detecte claro/escuro pelo tema do sistema e, no Linux, use o accent-color do GSettings quando disponível; mantenha menta como fallback. Em janelas estreitas, compacte a navegação e empilhe descoberta e chamada sem comprimir rótulos.
- A chamada e o modo mini compartilham o visor de player, com entrada em azul e saída em verde. No analisador de Áudio avançado, agrupe o espectro, o nível e o ajuste de cada canal em seu próprio painel. Empilhe os painéis em janelas estreitas.
- O analisador desenha espectros FFT medidos em uma grade com escala de frequência. Sem chamada, mostre uma grade neutra e estado “Sem chamada”, nunca um espectro de demonstração; RMS exibe “—” sem áudio, e não mostre fase sem uma referência relativa válida.
- A interface nunca bloqueia esperando rede ou áudio. Rede usa o worker e eventos; processamento e análise rodam fora da `view()` e compartilham snapshots sem bloqueio.

## Estado atual / primeiros passos

- Workspace com 6 crates; **rede e áudio funcionando** (UDP + handshake + mDNS; cpal + Opus 48 kHz + jitter buffer). GUI integrada aos dois.
- Comandos reais:

```sh
cargo build --workspace          # compila tudo
cargo test --workspace           # testes (protocolo + roundtrip Opus)
cargo test -p audiolan-net -- --ignored      # e2e de rede (requer mDNS multicast local)
cargo test -p audiolan-audio -- --ignored    # fumaça de áudio (requer microfone/saída)
cargo test -p audiolan-audio --test devices -- --ignored --nocapture  # lista dispositivos e amostras cruas
cargo run                        # binário único atualizado (GUI)
bash scripts/build-windows.sh    # cross-build release MSVC (requer cargo-xwin/Clang/CMake/Ninja/LLVM)
```

- Estrutura:
  - `crates/proto` — formato do datagrama UDP, porta 47823, serviço mDNS `_audiolan._udp.local.`
  - `crates/net` — worker em thread própria (runtime tokio current-thread); GUI fala com ele via `NetHandle::spawn/poll/send` (nunca bloqueia a UI). `CmdSender` (clonável) é o lado só-de-envio usado pelo áudio.
  - `crates/audio` — `AudioEngine`: captura cpal (48 kHz, downmix p/ mono, F32/I16/U16) → processamento opcional de voz → Opus 20 ms → `Command::SendAudio`; recepção → decoder → jitter buffer (~100 ms pré-buffer, reset acima de 0,5 s) → saída. RMS, espectros FFT, fase relativa opcional, mute, ganhos e parâmetros de voz via estado atômico.
  - `crates/app` — GUI iced compartilhada; liga `NetEvent::Audio` ao `AudioEngine::play` e lê o nível real no tick.
  - `crates/audiolan` — binário único; inicia em descoberta e permite alternar o papel na tela principal.
- Pré-requisitos do sistema: `libopus` (pkg-config) e ALSA dev — presentes nesta máquina.
- Testes e2e (rede e áudio) estão `#[ignore]` (precisam de rede/dispositivos); rodar manualmente com os comandos acima.
- Armadilha de áudio: **não use `eprintln!`/logs dentro dos callbacks do cpal** — causa stalls de segundos no stream (já aconteceu).

## Armadilhas para sessões iniciais

- Todas as escolhas de arquitetura estão em "Decisões tomadas" acima — não troque UDP/Opus/iced/tokio/cpal silenciosamente; se precisar mudar, registre no arquivo.
- A GUI nunca deve bloquear esperando rede/áudio: rede vive no worker (`NetHandle::poll` no tick do iced), áudio vive em callbacks `cpal`.
- A topologia de dois dispositivos significa que não há fan-out para múltiplos clientes a projetar, a menos que o usuário peça; mantenha o servidor simples (aceita o primeiro peer e recusa tentativas concorrentes com BYE).
- Somente LAN: não há TLS/certificados nem autenticação implícitos por padrão, mas confirme antes de transmitir qualquer coisa sensível.
