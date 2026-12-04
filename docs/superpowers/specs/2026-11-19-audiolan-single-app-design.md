# Audiolan em um único aplicativo

## Intenção

Distribuir e executar o Audiolan por meio de um único executável. A pessoa abre o app nos dois computadores e escolhe, na tela principal, entre criar uma sala e conectar-se a um computador. Depois da conexão, os dois lados falam e ouvem simultaneamente.

## Objetivos

- Gerar `audiolan` no Linux e `audiolan.exe` para Windows x64.
- Manter criar sala e conectar disponíveis na mesma tela, sem tela de boas-vindas vazia.
- Manter mute, volume, estado da chamada, descoberta LAN e qualidade da rede visíveis.
- Deixar FFT, equalizador e efeitos disponíveis em “Áudio avançado”, recolhido por padrão.
- Manter UDP, mDNS, Opus 48 kHz, CPAL e a topologia de um par.

## Fora de escopo

- Alterar protocolo, transporte, codec ou política de gravação.
- Conectar automaticamente sem escolha da pessoa.
- Fan-out para mais de um par ou serviço de relay.

## Abordagens

1. **Um app com escolha explícita de modo na tela principal (escolhida):** iniciar em descoberta e permitir alternar entre “Conectar” e “Criar chamada”. Reutiliza o worker e o handshake atuais; fica claro qual computador anuncia o serviço.
2. **Negociação automática de papéis:** todos anunciam e descobrem ao mesmo tempo. Reduz um clique, mas exige coordenação de papéis e resolução de conexões simultâneas e ambíguas.
3. **Executável único com argumento de linha de comando:** manter papéis fixos via flags. Evita a troca no app, mas conserva o fluxo de escolher servidor/cliente antes de abrir a GUI.

## Comportamento

- O executável inicia na tela principal em modo de descoberta de cliente.
- “Conectar” mantém ou reinicia a descoberta mDNS; os computadores encontrados aparecem ali e podem ser selecionados.
- “Criar chamada” encerra a descoberta do cliente e inicia o anúncio do serviço local.
- A troca de modo só é permitida quando não há chamada ativa. O código também ignora pedidos de troca durante uma chamada.
- A chamada segue full-duplex, com mute e ganhos locais; a janela mini continua compartilhando o estado.
- O executável será `audiolan` no Linux e `audiolan.exe` no Windows.

## Restrições

- A conexão continua limitada a um cliente e um servidor.
- Sem internet, gravação ou retransmissão de áudio.
- O build Windows é cross-build; validação nativa de WASAPI, multicast e janela depende de Windows 11.
