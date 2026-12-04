# Audiolan — componentes visuais inspirados em iOS

## Intenção

Dar à GUI desktop do Audiolan um acabamento de app móvel moderno inspirado em iOS, com controles mais táteis e hierarquia mais clara, sem fazer a aplicação parecer uma simulação de celular. A estrutura de chamada e descoberta permanece adequada a telas desktop e continua se adaptando a janelas estreitas.

## Objetivos

- Usar superfícies sobrepostas com contraste alto, cantos suaves e realces discretos em vez de caixas pesadas.
- Agrupar “Criar chamada” e “Conectar” em um seletor segmentado, com o estado ativo evidente.
- Tornar mute, ganho do microfone e volume mais próximos dos controles grandes e táteis de apps móveis.
- Apresentar dispositivos descobertos e qualidade de rede como cartões agrupados e fáceis de percorrer.
- Manter o modo mini como transformação da própria janela e preservar todos os dados/ações reais.

## Abordagens consideradas

1. **Componentes iOS dentro do layout desktop (proposta padrão):** mantém duas colunas quando há espaço e empilha em janelas estreitas, aplicando superfícies em camadas, seletor segmentado, botões arredondados e sliders de toque. Preserva visibilidade de rede e controles no uso desktop.
2. **Shell de celular adaptado à janela:** navegação inferior, uma coluna como padrão e painéis deslizantes para descoberta/qualidade. Aproxima mais um app de telefone, mas oculta dados úteis e deixa espaço vazio em janelas desktop largas.

## Proposta

- Manter Rust, iced, navegação atual, janela única, chamada em duas colunas no desktop e empilhamento responsivo.
- Adotar superfícies escuras em camadas com translucidez moderada, bordas finas e brilho de acento restrito a seleção/estado ativo; manter fallback opaco para garantir contraste e suporte consistente em Linux e Windows.
- Converter o par de ações “Criar chamada”/“Conectar” em um seletor segmentado de altura confortável, com seleção e estado de conexão diferenciados.
- Dar ao mute destaque de ação primária com área de toque maior e estado ativo/mudo claro; agrupar os sliders com rótulos e valores legíveis.
- Atualizar os cartões de computador e rede com espaçamento, ícones/status e separadores discretos, sem criar dados fictícios.
- Reutilizar estes componentes em modo mini, mantendo apenas par/status, mute, volume e ação de expandir.

## Tipografia

Escala revisada após a auditoria UX/UI: legenda 12 px, rótulo 14 px, corpo 15 px, seção 17 px, título 19–23 px e chamadas 25–35 px. Nenhum texto funcional fica abaixo de 12 px; valores técnicos continuam monoespaçados.

## Fora de escopo

- Trocar `iced`, adicionar WebView/framework ou dependências de UI.
- Alterar protocolo, rede, áudio, topologia, gravação ou processamento de voz.
- Implementar navegação por gestos ou imitar controles exclusivos do iPhone.

## Restrições e critérios de aceitação

- Aparência do sistema, accent color, legibilidade e contraste permanecem válidos nos temas claro/escuro.
- Nenhum componente espera por rede ou áudio; nenhum valor demonstrativo aparece.
- Todos os controles continuam ligados às mensagens e estado existentes.
- Modo mini continua usando a mesma janela; a tela completa e a versão estreita permanecem utilizáveis.

## Decisão

Aprovada pelo usuário em 2026-11-20: componentes iOS no layout desktop. A proposta mantém a estrutura desktop e aplica superfícies em camadas, seletor segmentado, controles táteis e cartões agrupados.
