# Search index model

AmpleFile's search index ranks by meaning with **IBM Granite Embedding 107M
Multilingual** (`granite-embedding-107m-multilingual`), by **IBM**, licensed
under the **Apache License, Version 2.0** (the `LICENSE` file beside this
one).

- Upstream model: https://huggingface.co/ibm-granite/granite-embedding-107m-multilingual
- The file shipped here, `granite-embedding-107m-multilingual-Q8_0.gguf`, is
  the GGUF conversion with Q8_0 quantization published by **bartowski**:
  https://huggingface.co/bartowski/granite-embedding-107m-multilingual-GGUF
- SHA-256: `15691dfe830257f569a1e3521977351d16eac18e48e414908dc98ed9b8455e07`

AmpleFile does not modify the model file. It runs it on this computer with
llama.cpp through node-llama-cpp (both MIT-licensed); nothing is sent
anywhere.
