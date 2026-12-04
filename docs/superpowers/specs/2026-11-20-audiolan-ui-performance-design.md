# Refinamento visual e de desempenho do Audiolan

## Intenção

Melhorar a fluidez e a clareza visual da interface que já segue o modelo 2 de player portátil, sem alterar o fluxo de chamadas ou os controles disponíveis. A tentativa de abertura observada nesta sessão encerrou sem deixar uma janela Audiolan visível; a causa deve ser identificada e corrigida se for reproduzível.

## Objetivos

- Tornar estado da chamada, dispositivo remoto e ações principais mais fáceis de localizar.
- Reduzir o trabalho de composição visual por atualização, especialmente a waveform que hoje cria 42 widgets por frame de UI.
- Preservar a leitura de dados reais de áudio/rede, o tema e o accent color do sistema, a interface em `iced` e o mini controle compartilhado.
- Fazer o mini controle ser um modo compacto da janela principal; não abrir outra janela nativa.
- Manter a rede responsiva e não bloquear a interface nem os callbacks de áudio.
- Garantir que a janela principal permaneça aberta ao iniciar o binário.

## Fora de escopo

- Trocar Rust, `iced`, Tokio, CPAL, Opus, UDP ou mDNS.
- Alterar topologia, protocolo, qualidade/latência do áudio ou controles de processamento.
- Adicionar telemetria, gravação, valores de demonstração ou dependências de runtime.

## Abordagens consideradas

1. **Polimento contido:** manter a estrutura atual, ajustar hierarquia, espaçamento e contraste, e reduzir apenas recomputações claramente redundantes. Menor risco e menor mudança visual.
2. **Refino integrado (proposta padrão):** redesenhar a waveform como um elemento de desenho único e leve, melhorar a hierarquia do painel de chamada e atualizar a apresentação de dados somente quando necessário, preservando a composição aprovada e os fluxos existentes. Equilibra fluidez, clareza e risco.

## Proposta

- Manter o tick de rede necessário e separar dele qualquer atualização visual que não precisa acompanhar o mesmo ritmo.
- Substituir as 42 barras como widgets independentes por um desenho único que use o nível de áudio medido; nenhum sinal ou métrica será simulado.
- Dar prioridade visual ao estado e nome do par, mute, volume e ação de encerrar/conectar; manter descoberta, qualidade e áudio avançado acessíveis e legíveis em telas estreitas.
- Identificar por que o processo de GUI encerrou sem janela visível e corrigir o ciclo de abertura caso isso se repita em condições normais.
- Comparar a carga ociosa e a atualização da tela antes/depois; revisar os estados desconectado, buscando, conectado e mini controle.

## Restrições e critérios de aceitação

- Nenhuma espera de rede ou áudio ocorre na thread da GUI; callbacks do CPAL não recebem logs.
- As informações de áudio e rede continuam vindo dos snapshots e eventos reais.
- O tema claro/escuro, a cor do sistema e o contraste permanecem legíveis.
- A chamada e o mini controle continuam usando o mesmo estado, engine e worker.
- O modo mini redimensiona e redesenha a janela existente; há somente uma janela do app.
- A janela principal inicia e permanece visível; a UI atualiza de forma fluida sem trabalho gráfico desnecessário.

## Decisão

**Aprovado pelo usuário:** refino integrado. O usuário especificou que o mini controle deve ser a própria janela em modo compacto, sem abrir uma segunda janela. Isso substitui, para esta melhoria, o comportamento de janela mini separada descrito na especificação anterior do player.
