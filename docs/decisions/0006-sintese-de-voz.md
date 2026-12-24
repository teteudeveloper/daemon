# 0006: síntese de voz

**Situação:** aceita em 2026-12-24.

- **`espeak-ng` como programa separado:** ele é GPL. Executá-lo, em vez de vinculá-lo, evita a dependência direta da biblioteca. A questão da licença deve ser revista antes de distribuir o projeto.
- **Modelo sem quantização, na CPU:** preserva a qualidade e deixa a GPU para a IA. Com 6 threads, o i7-13620H gera áudio de 4 a 5 vezes mais rápido que o tempo real. Uma frase de 4,5 s leva cerca de 0,9 s, e o processo chega a cerca de 510 MB de RAM.
- **Modelos em `~/.local/share/daemon/models`:** a especificação sugeria `assets/models`, mas o serviço instalado não terá acesso à pasta do projeto. O script fixa a versão e confere o SHA-256 de cada arquivo.
- **Normalização só em português:** os outros idiomas ficam para a etapa 5.
- **Correção de pronúncia por voz:** é um comando direto, então fica para a etapa 3. Até lá, o dicionário é editado em `~/.config/daemon/pronunciation.toml`.
