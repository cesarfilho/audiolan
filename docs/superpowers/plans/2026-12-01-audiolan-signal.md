# Audiolan Signal — plano de implementação

> Para execução: usar `superpowers:executing-plans`, etapa por etapa, e verificar o resultado antes de avançar.

**Objetivo:** adaptar a interface iced ao protótipo Signal aprovado, priorizando o player compacto durante outras atividades e preservando a comunicação real existente.

**Arquitetura:** manter o worker de rede, o motor de áudio e a máquina de estados; reorganizar a apresentação e adicionar um histórico de eventos somente em memória. Reaproveitar medidores, paleta, atalhos e gestão da janela já existentes. O HTML é referência visual e de navegação, não fonte de dados.

**Tecnologia:** Rust, iced 0.13 com `canvas`, tokio, cpal, Opus e mDNS; Linux e Windows.

**Referência visual:** `docs/prototipos/audiolan-console.html`. O protótipo contém dados e métricas simulados e não foi validado visualmente em navegador nesta sessão; capturar referências antes de implementar.

## Restrições globais

- O pedido atual substitui a direção visual anterior, não as decisões de rede, áudio, privacidade e acessibilidade em `AGENTS.md`.
- A descoberta começa ao abrir; proposta de partida compacta do protótipo é aplicada sem bloquear busca, com expansão acessível.
- Microfone começa mudo; aceite explícito antes de abrir áudio; nenhuma gravação. Apenas uma chamada por vez.
- Tema claro/escuro do sistema, fallback escuro, acento do sistema no Linux quando disponível; manter legibilidade no tema claro.
- Sem dados fictícios, fase relativa inventada ou métricas antes de amostras. `view()` não bloqueia e não faz processamento de áudio.
- Histórico desta versão fica apenas em memória e é apagado ao fechar. Não alegar persistência. Não confundir sala anunciada com chamada ativa ou disponibilidade garantida.
- Modo mini sempre no topo sujeito ao compositor; sem roubar foco. Áudio Windows usa padrão; seleção Linux vale para próxima chamada.

## Pesquisa por componente e decisão

| Componente | Referência e decisão para iced 0.13 |
|---|---|
| Janela e mini | O projeto já implementa `OpenMini`, tamanho restaurável e integração Hyprland. Reaproveitar e verificar resize/level na API efetiva 0.13; não assumir paridade com documentação latest 0.14. Usar decoração nativa e não prometer sempre-no-topo em todo compositor. [Janela iced 0.13.1](https://docs.rs/iced/0.13.1/iced/window/index.html). |
| Estrutura e painéis | `row`, `column`, `container` e estilos por estado; bordas finas e superfícies escuras em camadas, seguindo medidas do HTML. [Widgets iced 0.13.1](https://docs.rs/iced/0.13.1/iced/widget/index.html). |
| Tipografia e visor | Reutilizar `MONO` e fontes sans existentes; texto principal 14–16 px, legenda funcional ≥12 px; texto claro e estados escritos além da cor. Amostragem do protótipo como referência, sem copiar caracteres decorativos que não correspondem a áudio. |
| Botões e abas | `button` com estilo ativo, hover, pressionado, desabilitado e foco; destinos disponíveis, solicitações e histórico com contadores reais. Reutilizar tratamento de teclado existente. [Button 0.13.1](https://docs.rs/iced/0.13.1/iced/widget/button/index.html). |
| Volume e ganho | `slider` nativo estilizado, valores numéricos e operação por teclado já suportada pela aplicação; não mudar semântica de ganho. [Slider 0.13.1](https://docs.rs/iced/0.13.1/iced/widget/slider/index.html). |
| Medidores entrada/saída | Reutilizar `player_waveform_levels` e snapshots existentes, desenhar segmentos via `Canvas` se necessário; azul para entrada, verde para saída; zero com mic mudo/sem áudio, sem animação inventada. [Canvas 0.13.1](https://docs.rs/iced/0.13.1/iced/widget/canvas/index.html). |
| Lista e histórico | `scrollable` e linhas nativas; ordenar descoberta de forma estável e histórico do mais recente para o mais antigo. Cancelada, rejeitada, atendida e encerrada são eventos locais distintos; IP como fallback de nome. [Scrollable 0.13.1](https://docs.rs/iced/0.13.1/iced/widget/scrollable/index.html). |
| Ícones | Reaproveitar `Icon` vetorial do projeto para microfone, volume, expansão e encerramento; acrescentar variantes coerentes, evitando emoji dependente de plataforma. |
| Acessibilidade | Foco visível, operação por teclado, estados com texto e contraste; usar [W3C foco visível](https://www.w3.org/WAI/WCAG22/Understanding/focus-appearance) como referência de projeto, sem afirmar conformidade automática de app nativo. Reduzir movimento existente e manter medidores funcionais. |

## Pontos de atenção para revisão

1. Solicitação cancelada enquanto painel está aberto não deve permanecer como pendente.
2. BYE, falha de áudio e timeout exibem motivo coerente sem duplicar histórico ou reativar mic.
3. Serviços mDNS expirados desaparecem; usuário não vê salas ocupadas como disponíveis sem evidência.
4. Voltar do mini restaura tamanho e estado; compositor pode ignorar always-on-top.
5. Escala alta, textos longos e janela estreita não cortam mute, volume, pedido de aceite ou encerramento.

## Mapa de arquivos

- `crates/app/src/lib.rs`: estado de chamada, transições, mensagens, tema e janela; manter regras de negócio aqui inicialmente.
- `crates/app/src/layout.rs`: composição de chamada, descoberta, mini e controles; extrair componentes Signal para `crates/app/src/signal.rs` se necessário para legibilidade.
- `crates/app/src/keyboard_controls.rs`: foco e acionamento por teclado.
- `crates/app/src/audio_check.rs`: preservar teste explícito e liberação dos dispositivos.
- `crates/net/src/lib.rs`: fonte dos eventos reais; alterar somente se uma distinção necessária não for representável pelos eventos existentes.
- `docs/prototipos/audiolan-console.html`: referência congelada; não usar como implementação do app.

## Etapa 1 — referência e linha de base

- [ ] Capturar o HTML em mini, expandido, abas, solicitação, chamada ativa e janela estreita; anotar dimensões e cores, e diferenciar simulação de comportamento real.
- [ ] Executar `cargo test --workspace` e `cargo build --workspace`; registrar falhas preexistentes. Inspecionar a GUI atual em Linux antes de alterar.
- [ ] Definir comparação lado a lado nas mesmas dimensões lógicas, tema e escala. Anotar diferenças intencionais: dados reais, tema claro, privacidade e decoração nativa.

## Etapa 2 — estados e histórico de sessão

- [ ] Em `crates/app/src/lib.rs`, adicionar modelo limitado de eventos em memória com nome/IP, instante e resultado (`Atendida`, `Rejeitada`, `Cancelada`, `Encerrada`, `Falha`), e aba selecionada. Não registrar áudio.
- [ ] Alimentar o modelo nas transições `IncomingCall`, `IncomingCallCancelled`, `Connected`, `CallRejected`, `CallEnded`, `Disconnected` e na recusa local, evitando registro duplo; não classificar tentativa pendente como atendida.
- [ ] Testar solicitação cancelada, recusa local/remota, chamada aceita e encerrada, queda, duplicação e histórico vazio. Executar `cargo test -p audiolan-app` (confirmar nome no Cargo.toml antes da execução).
- [ ] Não representar chamadas em andamento de terceiros: mDNS atual informa apenas serviço descoberto, sem estado global de ocupação confiável.

## Etapa 3 — linguagem visual e componentes

- [ ] Mapear cores, espaçamentos e tipografia do HTML para `SemanticPalette` e constantes existentes; fornecer variantes claras legíveis, com cor sem significado exclusivo.
- [ ] Implementar painéis, cabeçalhos, abas e botões em componentes reutilizáveis; manter foco de teclado, texto ≥12 px e estados desabilitados claros.
- [ ] Adaptar sliders e medidores segmentados para dois canais, usando dados reais e atualizações existentes. Sem chamada mostrar níveis vazios e rede “Aguardando dados”.
- [ ] Verificar contraste, foco e visual em claro/escuro, janela estreita e escala alta; comparar capturas com a referência da etapa 1.

## Etapa 4 — descoberta e solicitação

- [ ] Reorganizar a página de chamada em Disponíveis, Solicitações e Histórico, usando `PeerFound`/`PeerRemoved` e estado real. Mostrar sala local anunciada e ação de criar; nenhuma linha de exemplo.
- [ ] Solicitação apresenta IP e aceitar/recusar; cancelamento a remove imediatamente. Exibir estado vazio e contadores consistentes.
- [ ] Histórico mostra resultados locais e informa que dura somente a sessão. Uma chamada ativa mostra o par sem duplicar uma sala disponível.
- [ ] Testar descoberta vazia, remoção mDNS, pedido aceito/recusado/cancelado e rejeição de cliente concorrente; testar acesso em largura estreita e teclado.

## Etapa 5 — player da chamada e janela mini

- [ ] Implementar no mini identidade do par, estado de conexão, medidores separados, mute com estado e ação, volume e encerramento afastado; expansão preserva a sessão.
- [ ] No player expandido, manter os mesmos dados, ganhos, qualidade e acesso a dispositivos/diagnóstico. Mostrar motivo de perda e falha de áudio nos dois modos.
- [ ] Reutilizar gerenciamento de tamanho e always-on-top; iniciar no modo compacto mantendo descoberta ativa e opção de expansão, sem ativar microfone.
- [ ] Testar transições mini/expandido, mute inicial, ajuste de volume, queda, falha de áudio, encerramento remoto/local e ausência de reconexão após término voluntário.

## Etapa 6 — áudio avançado e configurações

- [ ] Aplicar o mesmo sistema visual ao analisador, equalizador e efeitos existentes; preservar valores reais, estado desligado inicial e espectro neutro sem chamada.
- [ ] Preservar seleção de dispositivos e teste explícito sem bloquear a UI; conferir liberação antes de chamada. Não apresentar opções sem implementação.
- [ ] Exercitar foco, sliders, navegação, movimento reduzido, modos claro/escuro e mudança de tamanho.

## Etapa 7 — validação final

- [ ] Executar `cargo fmt --all -- --check`, `cargo test --workspace` e `cargo build --workspace`.
- [ ] Rodar `cargo test -p audiolan-net -- --ignored` onde multicast estiver disponível e os testes ignorados de áudio com dispositivos reais; documentar qualquer limitação.
- [ ] Executar `bash scripts/build-windows.sh` se toolchain estiver disponível; conferir modo mini, escala, áudio padrão e teclado em Windows real quando possível.
- [ ] Comparar capturas da aplicação com o HTML nas telas e dimensões da etapa 1; registrar diferenças e corrigi-las. Validar descoberta, solicitação, aceite, mute, volume, perda e encerramento com dois dispositivos reais.
- [ ] Revisar privacidade, ausência de bloqueio da UI e vazamento de dados simulados. Registrar verificações executadas e pendentes.
