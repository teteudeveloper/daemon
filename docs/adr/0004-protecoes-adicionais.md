# 0004: proteções além da especificação

**Situação:** aceita em 2026-12-24.

- **Abrir arquivos nem sempre é livre:** `.desktop`, scripts e executáveis exigirão confirmação, pois abri-los pode rodar código (etapa 3).
- **Pastas sempre excluídas:** chaveiros, credenciais, perfis de navegador e os arquivos do próprio Daemon ficam protegidos mesmo que a lista do usuário seja esvaziada. Quem usar a lista deve resolver links simbólicos antes de comparar caminhos.
- **IA só neste computador:** a configuração recusa endereços que não sejam locais.
- **Palavras fracas não confirmam:** "sim", "tá" e semelhantes são recusadas como palavra de confirmação.
- **Resposta dada a tempo vale:** o prazo compara o início da resposta, não o fim da transcrição.
