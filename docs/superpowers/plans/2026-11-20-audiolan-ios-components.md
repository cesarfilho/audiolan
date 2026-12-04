# Audiolan — refinamento de componentes inspirados em iOS

## Objetivo
Dar aos controles da chamada uma sensação tátil e uma hierarquia visual de app móvel moderno, preservando o layout desktop, os dados reais e o mini modo na mesma janela.

## Alterações
1. Trocar os dois botões de papel por um seletor segmentado com trilho compartilhado e estado ativo em superfície elevada.
2. Refinar o controle de mute com botão circular/compacto maior e estados claro, mudo e indisponível.
3. Agrupar ganhos em uma superfície única, aumentar a área de interação aparente e suavizar sliders/raios dos botões.
4. Aplicar cartões com níveis de superfície, bordas sutis e melhor separação às descobertas e à qualidade de rede.
5. Preservar os handlers iced atuais, suporte claro/escuro, layout estreito e modo mini na janela existente.

## Limites
Sem dependências novas, sem mudanças em áudio/rede e sem valores fictícios. A validação será formatação, compilação e inspeção disponível da UI; a suíte de testes não será executada nesta tarefa.

## Execução
Editar `crates/app/src/layout.rs` e `crates/app/src/lib.rs`; em seguida rodar `rtk rustfmt`, `rtk cargo build -p audiolan` e `rtk git diff --check`.

## Estado

- [x] Auditar os tamanhos de fonte em todas as páginas e aplicar escala compartilhada (mínimo 11 px)
- [x] Inspecionar a tela desktop com a nova escala; rótulos e métricas continuam encaixados

- [x] Seletor segmentado e controles táteis
- [x] Cartões agrupados e indicadores de rede
- [x] Preservar janela única, dados reais e temas
- [x] Formatação, compilação e diff check
