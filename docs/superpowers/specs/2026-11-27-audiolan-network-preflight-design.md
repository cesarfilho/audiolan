# Diagnóstico de rede no início — Audiolan

## Intenção

Ao abrir o Audiolan no Linux ou Windows, mostrar se esta instância tem uma interface e um endereço de rede local utilizáveis e se a descoberta mDNS está funcionando. Ao escolher “Criar chamada”, mostrar se o servidor conseguiu abrir UDP/47823 e anunciar o serviço. Isso deve ajudar a identificar problemas de rede e apontar quando firewall, isolamento entre dispositivos ou configuração do roteador podem estar envolvidos.

## Objetivos

- Começar as verificações em segundo plano, sem bloquear a interface.
- Reaproveitar os eventos reais do worker de rede: estado da interface, busca mDNS no cliente, bind UDP e anúncio mDNS no servidor.
- Apresentar estados compreensíveis e instruções curtas para problemas encontrados.
- Ter o mesmo comportamento básico em Linux e Windows.

## Fora de escopo

- Alterar regras de firewall, abrir portas ou pedir elevação administrativa.
- Afirmar que a rede está acessível pela Internet; Audiolan é LAN-only.
- Declarar que o firewall está bloqueando apenas porque nenhum peer foi encontrado. Ausência de peer também pode significar que o outro app não está anunciando ou que os dispositivos estão em redes isoladas.
- Fazer sondagens a hosts externos.

## Abordagens consideradas

1. **Diagnóstico comum e não invasivo (proposta recomendada):** verificar interface/endereço local, usar a busca/anúncio mDNS já executada pelo app e tratar o bind de UDP/47823 do servidor como teste de disponibilidade da porta. Distinguir “descoberta ativa, nenhum peer encontrado” de “falha ao iniciar descoberta/anúncio”. Ao não encontrar peer, sugerir checar mesma rede e firewall sem afirmar uma causa. Tem paridade entre Linux e Windows e não altera configurações do sistema.
2. **Consultar o firewall do sistema:** além das verificações comuns, ler o estado do firewall com ferramentas próprias de cada sistema. Pode mostrar mais dados, mas distribuições Linux têm ferramentas e políticas diferentes, e a verificação não garante que o tráfego mDNS/UDP esteja liberado em todas as interfaces.
3. **Tela bloqueante de pré-verificação:** interromper a entrada até a pessoa confirmar os problemas. Foi descartada porque o Audiolan deve permanecer utilizável enquanto rede e áudio inicializam e porque descoberta sem peers não é necessariamente um erro.

## Proposta de funcionamento

- Ao abrir no modo cliente, iniciar o diagnóstico junto com a descoberta já existente. Exibir interface/endereço e estado da busca; se nenhum peer surgir, manter “buscando” e oferecer orientação, sem classificar a rede como quebrada.
- Ao selecionar “Criar chamada”, iniciar o servidor como hoje. Sucesso no bind e no anúncio mDNS confirma disponibilidade local do serviço. Falha de bind mostra que UDP/47823 não pôde ser usada e o erro retornado pelo sistema.
- Se a interface/endereço local não puder ser obtida ou o daemon mDNS falhar, mostrar a falha específica e uma orientação para revisar rede e regras do firewall.
- Exibir o resumo na tela principal e manter detalhes acessíveis sem modal bloqueante. Não instalar dependências específicas de Windows ou Linux para ler regras de firewall.

## Limites e restrições

Abrir UDP/47823 localmente não prova que outro computador consegue chegar à porta. A descoberta mDNS recebida é evidência de multicast local funcionando naquele sentido, mas nenhum peer encontrado não identifica sozinho a causa. Portanto o app deve usar estados como “não encontrado” ou “possível bloqueio”, e não “firewall bloqueado”, sem evidência direta.

O worker de rede já roda fora da UI e emite status; a mudança deve manter esse modelo e reutilizar a porta 47823 e o serviço `_audiolan._udp.local.` existentes.
