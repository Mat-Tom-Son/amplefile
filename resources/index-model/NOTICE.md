# Search index model

AmpleFile's search index ranks by meaning with **IBM Granite Embedding 107M
Multilingual** (`granite-embedding-107m-multilingual`), by **IBM**, licensed
under the **Apache License, Version 2.0** (the `LICENSE` file beside this
one).

- Upstream model: https://huggingface.co/ibm-granite/granite-embedding-107m-multilingual
  at revision `d6cffd338414d6a1c1f5decfad5fec62eebc90d5`.
- The file shipped here, `granite-embedding-107m-multilingual-Q8_0.gguf`, is
  the GGUF conversion with Q8_0 quantization published by **bartowski**:
  https://huggingface.co/bartowski/granite-embedding-107m-multilingual-GGUF
  at revision `52fed1c818636b7cb8c4e4e3ae73189efeb78081`.
- SHA-256: `15691dfe830257f569a1e3521977351d16eac18e48e414908dc98ed9b8455e07`
- Neither repository ships a NOTICE file (nor a LICENSE file; IBM states the
  Apache-2.0 licence in its model card, and the GGUF records
  `general.license = apache-2.0`), so there are no NOTICE contents to carry
  forward; the licence text beside this file is the Apache License 2.0.

AmpleFile does not modify the model file. It runs it on this computer with
llama.cpp and ggml through node-llama-cpp; nothing is sent anywhere. The
licences of the code in those binaries are in `licenses/`:

- `llama.cpp-and-ggml.txt`: llama.cpp and ggml, MIT, the ggml authors (ggml's
  Metal kernels also credit Jeffrey Quesnelle and Bowen Peng, MIT, for YaRN);
- `nlohmann-json.txt`: nlohmann/json, MIT, Niels Lohmann;
- `cpp-httplib.txt`: cpp-httplib, MIT, yhirose;
- `sheredom-subprocess.txt`: subprocess.h, public domain (Unlicense);
- `node-llama-cpp.txt`: node-llama-cpp and its prebuilt binaries, MIT, Gilad S.

They come from the llama.cpp source that node-llama-cpp 3.22.4 bundles.
