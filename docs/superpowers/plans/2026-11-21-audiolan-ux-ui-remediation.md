# Plano: correções UX/UI do Audiolan

## Objetivo

Aplicar as correções priorizadas na auditoria UX/UI: encerramento previsível, consentimento antes de transmitir microfone, seleção de dispositivos de áudio, affordances honestas, tipografia legível e navegação compacta clara. Preservar Rust, iced, CPAL, UDP/Opus, uma janela e a arbitragem aprovada (primeira conexão aceita; concorrentes recusados).

## Escopo e não objetivos

- O usuário encerra a chamada sem iniciar nova busca/serviço automaticamente.
- Uma chamada recebida aguarda aceitação explícita antes do handshake e do áudio. Chamadas concorrentes continuam sendo recusadas pela regra já aprovada.
- O microfone inicia no mudo; a pessoa ativa a transmissão explicitamente.
- A pessoa pode escolher os dispositivos de entrada e saída, com indicação clara do dispositivo ativo e erro legível quando uma seleção deixa de existir.
- Linhas somente informativas deixam de parecer botões.
- Nenhum texto funcional usa tamanho abaixo de 12 px; textos técnicos recebem hierarquia e contraste suficientes.
- Navegação estreita comunica seus destinos; janela principal mantém legibilidade e modo mini continua redimensionando a mesma janela.
- Não trocar framework, protocolo de áudio, codec, transporte ou topologia. Não adicionar gravação.

## Abordagem

1. **Preservar a rede existente e inserir aprovação antes do handshake (escolhida):** o servidor guarda o primeiro HELLO como pendente e notifica a GUI; só responde HELLO e fixa o peer após aceite. Evita transmitir áudio antes da decisão e mantém o contrato de um peer.
2. **Aceitar e iniciar áudio no mudo:** menor alteração de rede, mas o solicitante ainda entra numa sessão sem consentimento explícito do receptor. Não atende completamente ao risco descrito na auditoria.
3. **Alterar somente rótulos da interface:** barato, mas não muda o início de captura nem oferece controle real de dispositivo. Não atende aos achados funcionais.

## Arquivos e responsabilidades

- `crates/net/src/lib.rs`: evento de chamada recebida, comandos aceitar/recusar e estado pendente do servidor.
- `crates/app/src/lib.rs`: transições explícitas de aceitar, rejeitar, encerrar e reconectar; seleção de áudio; mudo inicial; dimensões da janela.
- `crates/audio/src/lib.rs`: enumeração de dispositivos e inicialização por dispositivo selecionado.
- `crates/app/src/layout.rs`: confirmação de chamada, escolhas de dispositivo, configurações não interativas, navegação compacta e escala tipográfica.
- `docs/superpowers/plans/2026-11-21-audiolan-ux-ui-remediation.md`: este plano e estado de execução.

## Tarefas

1. **Separar encerramento manual de perda de conexão.** Criar transição terminal para encerramento/cancelamento explícito, limpar timer de retry e devolver a interface a um estado ocioso. Manter retry apenas para desconexão inesperada. Atualizar texto/ações de estado.
2. **Adicionar aceite explícito da chamada.** No servidor, manter o primeiro endereço HELLO pendente, emitir evento à GUI e não responder com HELLO até o aceite. Aceitar inicia o handshake; recusar responde BYE e libera a sala. Ignorar/rejeitar chamadas concorrentes conforme a regra existente. Exibir quem está chamando e ações Aceitar/Recusar.
3. **Proteger o microfone.** Iniciar o motor de áudio em mudo. Mostrar o estado antes de ativar e manter o medidor de sinal distinto do estado do interruptor.
4. **Selecionar entrada e saída.** Expor IDs estáveis para a sessão e nomes legíveis via CPAL; abrir streams com os dispositivos escolhidos. Incluir seleção na página de áudio/configurações, refletir mudanças no estado e apresentar falhas sem perder a chamada de rede.
5. **Corrigir affordances e legibilidade.** Remover chevrons das informações estáticas; elevar tokens tipográficos (mínimo 12 px); aumentar área de controles pequenos sem prejudicar o modo mini.
6. **Melhorar navegação e restrições de janela.** Dar nomes compreensíveis aos destinos compactos e impedir que a janela principal caia abaixo de 560 × 430, sem impedir o modo mini na mesma janela. iced só configura um mínimo nativo estático; a GUI corrige o tamanho da janela principal nos eventos de redimensionamento, preservando o mínimo compacto no sistema.
7. **Revisar e compilar.** Inspecionar o diff, executar `cargo fmt --all -- --check`, `cargo build -p audiolan` e `git diff --check`. Não executar testes automatizados nesta tarefa.

## Critérios de aceite

- Encerrar chamada não retorna a “reconectando” nem reativa busca/serviço.
- O receptor vê a solicitação antes do áudio; recusar a interrompe e o solicitante vê a recusa sem retry automático.
- Aceitar a chamada não abre microfone transmitindo; o usuário ativa o microfone depois.
- Entrada e saída escolhidas são as efetivamente abertas pelo CPAL, com indicação de seleção atual.
- Linhas informativas não mostram seta de navegação; legenda mínima 12 px.
- A navegação compacta oferece destino entendível e o mini continua sendo a janela principal.
- `cargo run` continua selecionando o único binário padrão `audiolan`.

## Verificação e limites

Executar formatação, build principal e checagem de diff; testes automatizados ficam fora desta execução. A revisão manual de chamadas com dois dispositivos, troca/remoção de dispositivos em tempo real e escalas de tela Linux/Windows ainda requer ambiente com pares e dispositivos de áudio disponíveis.

## Estado

- [x] Tarefa 1 — ciclo de chamada
- [x] Tarefa 2 — aceite/rejeição
- [x] Tarefa 3 — microfone protegido
- [x] Tarefa 4 — dispositivos de áudio
- [x] Tarefa 5 — affordances e tipografia
- [x] Tarefa 6 — navegação e janela
- [x] Tarefa 7 — `cargo fmt --all`, `cargo build -p audiolan` e `git diff --check` concluídos
