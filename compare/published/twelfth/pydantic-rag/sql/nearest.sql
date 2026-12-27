SELECT coalesce(json_agg(n), '[]') FROM (SELECT url, title, content FROM doc_sections ORDER BY embedding <-> :'embedding' LIMIT 8) n;
